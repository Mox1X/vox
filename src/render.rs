mod palette;
mod text;

use std::{borrow::Cow, ops::Range, time::Instant};

use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use vox::{
    app::{App, LyricsStatus, PlaybackKey},
    ipc::{Feed, PlaybackMode, TrackMetadata},
    timeline::Timeline,
};

use crate::animation::Animation;
pub use palette::ColorMode;
use text::{Row, clean, wrap};

const CONTEXT_ROWS: usize = 5;

pub struct Scene {
    colors: ColorMode,
    lyrics: Option<LyricsLayout>,
    motion: Animation,
    previous: Option<Observation>,
    area: Rect,
}

impl Scene {
    pub fn new(colors: ColorMode) -> Self {
        Self {
            colors,
            lyrics: None,
            motion: Animation::default(),
            previous: None,
            area: Rect::ZERO,
        }
    }

    pub fn update(&mut self, app: &App, area: Rect, now: Instant) -> bool {
        let observation = Observation::read(app.feed());
        let continuous = self
            .previous
            .zip(observation)
            .is_some_and(|(old, new)| old.follows(new));
        self.previous = observation;

        let resized = self.area != area;
        self.area = area;
        let (_, body) = layout(area);
        let (Some(key), LyricsStatus::Ready(timeline)) = (app.playback_key(), app.lyrics()) else {
            let cleared = self.lyrics.take().is_some();
            self.motion = Animation::default();
            return resized || cleared;
        };
        let rebuild = self
            .lyrics
            .as_ref()
            .is_none_or(|cached| cached.key != key || cached.width != body.width);
        if rebuild {
            self.lyrics = Some(LyricsLayout::new(key, body.width, timeline));
        }
        let lyrics = self.lyrics.as_ref().expect("layout for the current track");
        let active = app.active_group();
        let (anchor, visibility) = lyrics.anchor(active, body.height);
        let follow = !rebuild && !resized && continuous && body.height > 2;
        let changed = self.motion.update(now, active, anchor, visibility, follow);
        let frame_due = self.next_frame().is_some_and(|deadline| deadline <= now);
        resized || rebuild || changed || frame_due
    }

    pub fn next_frame(&self) -> Option<Instant> {
        self.motion.next_frame()
    }

    pub fn frame_drawn(&mut self, now: Instant) {
        self.motion.frame_drawn(now);
    }

    pub fn draw(&self, frame: &mut Frame<'_>, app: &App, now: Instant) {
        let area = frame.area();
        frame.render_widget(Block::default().style(self.colors.background()), area);
        let Feed::Snapshot { playback, .. } = app.feed() else {
            let status = match app.feed() {
                Feed::Disconnected => "Waiting for Ormancy Deck",
                _ => "Waiting for playback state",
            };
            self.message(frame, area, status);
            return;
        };
        let Some(track) = &playback.track else {
            self.message(frame, area, "Playback stopped");
            return;
        };
        let (header, body) = layout(area);
        self.draw_header(frame, header, track, playback.mode);
        match app.lyrics() {
            LyricsStatus::Waiting => self.message(frame, body, "Loading track"),
            LyricsStatus::Loading => self.message(frame, body, "Loading lyrics"),
            LyricsStatus::Missing => self.message(frame, body, "No .lrc file for this track"),
            LyricsStatus::Failed(error) => {
                self.message(frame, body, &format!("Lyrics unavailable · {error}"))
            }
            LyricsStatus::Ready(_) => {
                if let Some(lyrics) = self
                    .lyrics
                    .as_ref()
                    .filter(|lyrics| lyrics.width == body.width)
                {
                    self.draw_lyrics(frame, body, lyrics, app.active_group(), now);
                }
            }
        }
    }

    fn draw_header(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        track: &TrackMetadata,
        mode: PlaybackMode,
    ) {
        if area.is_empty() {
            return;
        }
        let name = track_title(track);
        let title = clean(&name);
        let artist = track
            .artist
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .map(clean);
        let paused = if mode == PlaybackMode::Paused {
            " · Paused"
        } else {
            ""
        };
        let title_space = usize::from(area.width).saturating_sub(paused.width());
        let title = text::shorten(&title, title_space);
        let full = match artist {
            Some(artist)
                if area.width >= 60 && title.width() + 3 + artist.width() <= title_space =>
            {
                format!("{title} · {artist}{paused}")
            }
            _ if title_space == 0 => text::shorten("Paused", usize::from(area.width)).into_owned(),
            _ => format!("{title}{paused}"),
        };
        self.line(frame, area, Line::styled(full, self.colors.metadata()));
    }

    fn message(&self, frame: &mut Frame<'_>, area: Rect, message: &str) {
        if area.is_empty() {
            return;
        }
        let message = clean(message);
        let wrapped = wrap(&message, area.width);
        let height = wrapped.len().min(usize::from(area.height));
        let top = area.y + (area.height - height as u16) / 2;
        for (offset, row) in wrapped.into_iter().take(height).enumerate() {
            let area = Rect::new(area.x, top + offset as u16, area.width, 1);
            self.line(frame, area, Line::styled(row.text, self.colors.metadata()));
        }
    }

    fn draw_lyrics(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        lyrics: &LyricsLayout,
        active: Option<usize>,
        now: Instant,
    ) {
        if area.is_empty() {
            return;
        }
        let motion = self.motion.sample(now);
        let start = motion.anchor.round() as i64 - i64::from(center_row(area.height));
        let Some(group_range) = lyrics.groups.get(active.unwrap_or(0)) else {
            return;
        };
        let visible =
            group_range.start.saturating_sub(CONTEXT_ROWS)..group_range.end + CONTEXT_ROWS;
        for offset in 0..area.height {
            let Ok(index) = usize::try_from(start + i64::from(offset)) else {
                continue;
            };
            if !visible.contains(&index) {
                continue;
            }
            let Some((group, row)) = lyrics.rows.get(index) else {
                break;
            };
            let distance = (index as f64 - motion.anchor).abs();
            let focused = Some(*group) == active;
            let outgoing = motion
                .outgoing
                .filter(|(old, _)| old == group)
                .map_or(0.0, |(_, strength)| strength);
            let focus = if focused { motion.focus } else { outgoing };
            let line = if focus > 0.0 && self.colors != ColorMode::Plain {
                let mut column = 0;
                let spans = row
                    .text
                    .graphemes(true)
                    .map(|glyph| {
                        let fraction =
                            column as f64 / f64::from(row.width.saturating_sub(1).max(1));
                        column += glyph.width();
                        Span::styled(glyph, self.colors.lyric(distance, fraction, focus, focused))
                    })
                    .collect::<Vec<_>>();
                Line::from(spans)
            } else {
                Line::styled(&row.text, self.colors.lyric(distance, 0.0, focus, focused))
            };
            self.line(
                frame,
                Rect::new(area.x, area.y + offset, area.width, 1),
                line,
            );
        }
    }

    fn line(&self, frame: &mut Frame<'_>, area: Rect, text: Line<'_>) {
        frame.render_widget(Paragraph::new(text).centered(), area);
    }
}

fn layout(area: Rect) -> (Rect, Rect) {
    let width = area.width.min(72);
    let x = area.x + (area.width - width) / 2;
    let header = u16::from(area.height > 3);
    let gap = u16::from(area.height >= 10);
    (
        Rect::new(x, area.y, width, header),
        Rect::new(x, area.y + header + gap, width, area.height - header - gap),
    )
}

fn center_row(height: u16) -> u16 {
    height.saturating_sub(1) / 2
}

fn track_title(track: &TrackMetadata) -> Cow<'_, str> {
    if let Some(title) = track
        .title
        .as_deref()
        .filter(|name| !name.trim().is_empty())
    {
        return Cow::Borrowed(title);
    }
    track
        .path
        .file_name()
        .unwrap_or(track.path.as_os_str())
        .to_string_lossy()
}

struct LyricsLayout {
    key: PlaybackKey,
    width: u16,
    rows: Vec<(usize, Row)>,
    groups: Vec<Range<usize>>,
}

impl LyricsLayout {
    fn new(key: PlaybackKey, width: u16, timeline: &Timeline) -> Self {
        let mut rows = Vec::new();
        let mut groups = Vec::new();
        for group in 0.. {
            let Some(range) = timeline.group_range(group) else {
                break;
            };
            let start = rows.len();
            for line in &timeline.lines()[range] {
                rows.extend(
                    wrap(&clean(&line.text), width)
                        .into_iter()
                        .map(|row| (group, row)),
                );
            }
            groups.push(start..rows.len());
        }
        Self {
            key,
            width,
            rows,
            groups,
        }
    }

    fn anchor(&self, active: Option<usize>, height: u16) -> (f64, std::ops::RangeInclusive<f64>) {
        let Some(group) = self.groups.get(active.unwrap_or(0)) else {
            return (0.0, 0.0..=0.0);
        };
        let first = group.start as f64;
        let center = f64::from(center_row(height));
        let last_visible = f64::from(height.saturating_sub(1)) - center;
        let group_center = group.len().saturating_sub(1) as f64 / 2.0;
        (
            first + group_center.min(center),
            first - last_visible..=first + center,
        )
    }
}

#[derive(Clone, Copy)]
struct Observation {
    mode: PlaybackMode,
    received_at: Instant,
    position: u64,
}

impl Observation {
    fn read(feed: &Feed) -> Option<Self> {
        let Feed::Snapshot {
            playback,
            received_at,
            ..
        } = feed
        else {
            return None;
        };
        Some(Self {
            mode: playback.mode,
            received_at: *received_at,
            position: playback.position_ms?,
        })
    }

    fn follows(self, next: Self) -> bool {
        const MAX_PROJECTION: u128 = 250;
        const SEEK_THRESHOLD: u128 = 250;
        let elapsed = next
            .received_at
            .saturating_duration_since(self.received_at)
            .as_millis();
        self.mode == PlaybackMode::Playing
            && next.mode == PlaybackMode::Playing
            && next
                .position
                .checked_sub(self.position)
                .is_some_and(|delta| {
                    u128::from(delta) <= elapsed.min(MAX_PROJECTION) + SEEK_THRESHOLD
                })
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use ratatui::{
        Terminal,
        backend::TestBackend,
        style::{Color, Modifier},
    };
    use vox::{ipc::PlaybackState, lyrics::parse_lrc};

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
            let mut scene = Scene::new(ColorMode::TrueColor);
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
        let mut plain = Scene::new(ColorMode::Plain);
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
    }

    #[test]
    fn scene_stops_scheduling_frames_on_pause_seek_resize_and_track_change() {
        let now = Instant::now();
        let mut app = loaded_app(
            now,
            PlaybackMode::Playing,
            "[00:00]One\n[00:01]Two\n[00:02]Three\n[00:03]\n[00:04]Five",
        );
        let mut scene = Scene::new(ColorMode::TrueColor);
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
        step(&mut scene, 2_200, PlaybackMode::Playing, 0, 2, narrow);
        assert_eq!(scene.next_frame(), None);
        assert!(scene.lyrics.is_none());
    }
}
