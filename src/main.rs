mod animation;
mod render;

use std::{
    env,
    future::pending,
    io::{self, IsTerminal},
    path::PathBuf,
    time::Instant,
};

use clap::Parser;
use crossterm::event::{Event, EventStream, KeyCode, KeyEventKind, KeyModifiers};
use futures_util::StreamExt;
use tokio::{
    signal::unix::{SignalKind, signal},
    sync::watch,
};
use vox::{
    app::{App, LyricsRequest, PlaybackKey},
    ipc::{self, Feed},
    lyrics::{LyricsFuture, LyricsProvider, LyricsResult, SidecarLrc},
};

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Ormancy Deck now-playing socket [default: $XDG_RUNTIME_DIR/ormancy-now.sock]
    #[arg(long, value_name = "PATH")]
    socket: Option<PathBuf>,
    /// Keep the terminal background while using colored lyrics
    #[arg(long)]
    transparent: bool,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    let args = Args::parse();
    let path = args.socket.or_else(|| {
        let runtime_dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
        runtime_dir
            .is_absolute()
            .then(|| runtime_dir.join("ormancy-now.sock"))
    });
    let path = path.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "set XDG_RUNTIME_DIR or pass --socket PATH",
        )
    })?;
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("Vox requires a terminal"));
    }

    let (sender, receiver) = watch::channel(Feed::Disconnected);
    tokio::spawn(async move { ipc::subscribe(&path, sender).await });
    let mut palette = render::Palette::default();
    if args.transparent {
        palette.background = None;
    }
    run(receiver, &SidecarLrc, palette).await
}

async fn run(
    mut receiver: watch::Receiver<Feed>,
    provider: &dyn LyricsProvider,
    palette: render::Palette,
) -> io::Result<()> {
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let _restore = RestoreTerminal;
    let mut terminal = ratatui::try_init()?;
    let mut input = EventStream::new();
    let mut app = App::default();
    let mut scene = render::Scene::new(render::ColorMode::detect(), palette);
    let mut area = terminal.size()?.into();
    let mut load: Option<(PlaybackKey, LyricsFuture<'_>)> = None;
    let mut redraw = true;

    loop {
        let now = Instant::now();
        redraw |= app.refresh_active(now);
        redraw |= scene.update(&app, area, now);
        if redraw {
            terminal.draw(|frame| {
                if frame.area() != area {
                    area = frame.area();
                    scene.update(&app, area, now);
                }
                scene.draw(frame, &app, now);
            })?;
            scene.frame_drawn(now);
            redraw = false;
        }
        let deadline = [app.next_redraw(), scene.next_frame()]
            .into_iter()
            .flatten()
            .min();
        tokio::select! {
            _ = interrupt.recv() => break,
            _ = terminate.recv() => break,
            event = input.next() => match event.transpose()? {
                Some(Event::Key(key)) if key.kind == KeyEventKind::Press &&
                    (key.code == KeyCode::Char('q') ||
                        (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))) =>
                {
                    break;
                }
                Some(Event::Resize(_, _)) => {
                    area = terminal.size()?.into();
                    redraw = true;
                },
                Some(_) => {},
                None => break,
            },
            update = receiver.changed() => {
                update.map_err(io::Error::other)?;
                redraw |= apply_feed(&mut app, receiver.borrow_and_update().clone(), provider, &mut load);
            },
            (key, result) = wait_for_lyrics(&mut load) => {
                load = None;
                // A new snapshot can arrive while the provider's future completes.
                // Process it before applying these lyrics.
                if matches!(receiver.has_changed(), Ok(true)) {
                    redraw |= apply_feed(&mut app, receiver.borrow_and_update().clone(), provider, &mut load);
                }
                redraw |= app.finish_lyrics(key, result);
            },
            _ = wait_for_deadline(deadline) => {},
        }
    }
    Ok(())
}

fn apply_feed<'a>(
    app: &mut App,
    feed: Feed,
    provider: &'a dyn LyricsProvider,
    load: &mut Option<(PlaybackKey, LyricsFuture<'a>)>,
) -> bool {
    let update = app.apply_feed(feed);
    if load
        .as_ref()
        .is_some_and(|(key, _)| app.playback_key() != Some(*key))
    {
        *load = None;
    }
    if let Some(LyricsRequest { key, track }) = update.request {
        *load = Some((key, Box::pin(async move { provider.load(&track).await })));
    }
    update.redraw
}

async fn wait_for_lyrics(
    load: &mut Option<(PlaybackKey, LyricsFuture<'_>)>,
) -> (PlaybackKey, LyricsResult) {
    match load {
        Some((key, future)) => (*key, future.as_mut().await),
        None => pending().await,
    }
}

async fn wait_for_deadline(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
        None => pending().await,
    }
}

struct RestoreTerminal;

impl Drop for RestoreTerminal {
    fn drop(&mut self) {
        ratatui::restore();
    }
}
