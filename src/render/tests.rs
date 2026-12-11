use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use ratatui::{
    Terminal,
    backend::TestBackend,
    layout::Rect,
    style::{Color, Modifier},
};
use vox::{
    ipc::{Feed, PlaybackMode, PlaybackState, TrackMetadata},
    lyrics::parse_lrc,
};

use super::*;

fn feed(now: Instant, mode: PlaybackMode, position: u64, playback_id: u64) -> Feed {
    Feed::Snapshot {
        generation: 1,
        received_at: now,
        playback: PlaybackState {
            mode,
            playback_id: Some(playback_id),
            track: Some(TrackMetadata {
                path: PathBuf::from("/music/test.opus"),
                title: Some("Evening train".into()),
                artist: Some("Vox".into()),
                album: None,
            }),
            position_ms: Some(position),
            duration_ms: Some(60_000),
        },
    }
}

fn loaded_app(now: Instant, mode: PlaybackMode, text: &str) -> App {
    let mut app = App::default();
    let request = app.apply_feed(feed(now, mode, 0, 1)).request.unwrap();
    app.finish_lyrics(request.key, Ok(Some(parse_lrc(text).unwrap())));
    app.refresh_active(now);
    app
}

#[test]
fn terminal_layout_wraps_keeps_groups_and_uses_the_palette() {
    let now = Instant::now();
    let app = loaded_app(
        now,
        PlaybackMode::Paused,
        "[00:00]Море світла і довга фраза крізь нічне місто\n[00:00]東京\n[00:02]Далі",
    );
    for (width, height) in [(120, 32), (60, 16), (40, 12), (20, 6), (9, 3), (1, 1)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut scene = Scene::new(ColorMode::TrueColor, Palette::default());
        let area = terminal.size().unwrap().into();
        scene.update(&app, area, now);
        terminal.draw(|frame| scene.draw(frame, &app, now)).unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 0)].bg, Color::Rgb(11, 16, 25));
        let focused = |symbol| {
            buffer
                .content
                .iter()
                .find(|cell| cell.symbol() == symbol && cell.modifier.contains(Modifier::BOLD))
        };
        let first = focused("М").expect("the first row of the active group is visible");
        assert_eq!(first.fg, Color::Rgb(236, 247, 255));
        if width >= 20 {
            assert!(focused("京").is_some());
            assert_eq!(focused("о").unwrap().bg, Color::Rgb(11, 16, 25));
            assert_ne!(focused("о").unwrap().fg, first.fg);
        }
    }
    let mut plain = Scene::new(ColorMode::Plain, Palette::default());
    let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
    plain.update(&app, terminal.size().unwrap().into(), now);
    terminal.draw(|frame| plain.draw(frame, &app, now)).unwrap();
    assert!(
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .any(|cell| cell.symbol() == "М"
                && cell.modifier.contains(Modifier::BOLD)
                && cell.fg == Color::Reset
                && cell.bg == Color::Reset)
    );
    for colors in [ColorMode::TrueColor, ColorMode::Indexed] {
        let palette = Palette {
            background: None,
            ..Palette::default()
        };
        let mut transparent = Scene::new(colors, palette);
        transparent.update(&app, terminal.size().unwrap().into(), now);
        terminal
            .draw(|frame| transparent.draw(frame, &app, now))
            .unwrap();
        let first = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .find(|cell| cell.symbol() == "М")
            .unwrap();
        assert_eq!(first.bg, Color::Reset);
        assert_ne!(first.fg, Color::Reset);
        assert!(first.modifier.contains(Modifier::BOLD));
    }
}

#[test]
fn scene_stops_scheduling_frames_on_pause_seek_resize_and_track_change() {
    let now = Instant::now();
    let mut app = loaded_app(
        now,
        PlaybackMode::Playing,
        "[00:00]One\n[00:01]Two\n[00:02]Three\n[00:03]\n[00:04]Five",
    );
    let mut scene = Scene::new(ColorMode::TrueColor, Palette::default());
    let area = Rect::new(0, 0, 60, 16);
    scene.update(&app, area, now);
    let mut step = |scene: &mut Scene, elapsed, mode, position, id, area| {
        let time = now + Duration::from_millis(elapsed);
        app.apply_feed(feed(time, mode, position, id));
        app.refresh_active(time);
        scene.update(&app, area, time);
        scene.frame_drawn(time);
    };
    step(&mut scene, 950, PlaybackMode::Playing, 950, 1, area);
    step(&mut scene, 1_000, PlaybackMode::Playing, 1_000, 1, area);
    assert!(scene.next_frame().is_some());
    step(&mut scene, 1_050, PlaybackMode::Paused, 1_050, 1, area);
    assert_eq!(scene.next_frame(), None);
    step(&mut scene, 1_100, PlaybackMode::Playing, 1_050, 1, area);
    step(&mut scene, 1_150, PlaybackMode::Playing, 2_000, 1, area);
    assert_eq!(
        scene.next_frame(),
        None,
        "a seek to an adjacent group snaps"
    );
    step(&mut scene, 2_100, PlaybackMode::Playing, 2_950, 1, area);
    step(&mut scene, 2_150, PlaybackMode::Playing, 3_000, 1, area);
    assert!(
        scene.next_frame().is_some(),
        "an empty timed row still has a scroll position"
    );
    let narrow = Rect::new(0, 0, 20, 6);
    step(&mut scene, 2_160, PlaybackMode::Playing, 3_010, 1, narrow);
    assert_eq!(
        scene.next_frame(),
        None,
        "resizing settles on the active group"
    );
    step(&mut scene, 2_170, PlaybackMode::Playing, 1_990, 1, narrow);
    assert_eq!(scene.next_frame(), None, "backwards seek snaps");
    step(&mut scene, 2_190, PlaybackMode::Playing, 2_010, 1, narrow);
    assert!(scene.next_frame().is_some());
    step(&mut scene, 2_195, PlaybackMode::Playing, 1_990, 1, narrow);
    assert!(
        scene.next_frame().is_some(),
        "a small correction across a cue is still continuous"
    );
    step(&mut scene, 2_200, PlaybackMode::Playing, 0, 2, narrow);
    assert_eq!(scene.next_frame(), None);
}

#[test]
fn disconnect_and_reconnect_clear_text_and_cancel_the_pending_transition() {
    let now = Instant::now();
    let mut app = loaded_app(now, PlaybackMode::Playing, "[00:00]Before\n[00:01]After");
    let mut scene = Scene::new(ColorMode::TrueColor, Palette::default());
    let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
    let area = terminal.size().unwrap().into();
    scene.update(&app, area, now);
    for elapsed in [750, 1_000] {
        let time = now + Duration::from_millis(elapsed);
        app.apply_feed(feed(time, PlaybackMode::Playing, elapsed, 1));
        app.refresh_active(time);
        scene.update(&app, area, time);
    }
    assert!(scene.next_frame().is_some());
    let disconnected = now + Duration::from_millis(1_015);
    for update in [Feed::Disconnected, Feed::AwaitingSnapshot] {
        app.apply_feed(update);
        app.refresh_active(disconnected);
        scene.update(&app, area, disconnected);
        terminal
            .draw(|frame| scene.draw(frame, &app, disconnected))
            .unwrap();
        assert!(scene.next_frame().is_none());
        let output = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(output.contains("Waiting"));
        assert!(!output.contains("Before") && !output.contains("After"));
    }
    let mut reconnected = feed(disconnected, PlaybackMode::Playing, 1_000, 1);
    if let Feed::Snapshot { generation, .. } = &mut reconnected {
        *generation = 2;
    }
    let key = app.apply_feed(reconnected).request.unwrap().key;
    app.finish_lyrics(key, Ok(Some(parse_lrc("[00:00]Fresh").unwrap())));
    app.refresh_active(disconnected);
    scene.update(&app, area, disconnected);
    terminal
        .draw(|frame| scene.draw(frame, &app, disconnected))
        .unwrap();
    assert!(scene.next_frame().is_none());
    let output = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(output.contains("Fresh"));
    assert!(!output.contains("Before") && !output.contains("After"));
}
