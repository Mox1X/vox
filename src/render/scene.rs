use std::time::Instant;

use ratatui::{Frame, layout::Rect};
use vox::{
    app::{App, LyricsStatus},
    timeline::PlaybackObservation,
};

use crate::animation::{Animation, Frame as MotionFrame};

use super::{
    ColorMode, Palette,
    layout::{LyricsLayout, Stage},
};

pub struct Scene {
    colors: ColorMode,
    palette: Palette,
    lyrics: Option<LyricsLayout>,
    motion: Animation,
    previous: Option<PlaybackObservation>,
    area: Rect,
}

pub(super) struct LyricsView<'a> {
    pub layout: &'a LyricsLayout,
    pub motion: MotionFrame<'a>,
}

impl Scene {
    pub fn new(colors: ColorMode, palette: Palette) -> Self {
        Self {
            colors,
            palette,
            lyrics: None,
            motion: Animation::new(colors != ColorMode::Plain),
            previous: None,
            area: Rect::ZERO,
        }
    }

    pub fn update(&mut self, app: &App, area: Rect, now: Instant) -> bool {
        let observation = PlaybackObservation::from_feed(app.feed());
        let continuous = self
            .previous
            .zip(observation)
            .is_some_and(|(old, new)| new.follows(old));
        self.previous = observation;

        let resized = self.area != area;
        self.area = area;
        let body = Stage::new(area).body;
        let (Some(key), LyricsStatus::Ready(timeline)) = (app.playback_key(), app.lyrics()) else {
            let cleared = self.lyrics.take().is_some();
            self.motion.update(now, None, 0, 0..=0, false);
            return resized || cleared;
        };
        let rebuild = self
            .lyrics
            .as_ref()
            .is_none_or(|cached| cached.key != key || cached.width != body.width);
        let layout = if rebuild {
            self.lyrics
                .insert(LyricsLayout::new(key, body.width, timeline))
        } else {
            self.lyrics.as_mut().expect("current lyrics are cached")
        };
        let active = app.active_group();
        let (anchor, visibility) = layout.anchor(active, body.height);
        let follow = !rebuild && !resized && continuous && !body.is_empty();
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
        let stage = Stage::new(frame.area());
        let lyrics = self
            .lyrics
            .as_ref()
            .filter(|layout| layout.width == stage.body.width)
            .map(|layout| LyricsView {
                layout,
                motion: self.motion.sample(now),
            });
        super::draw(frame, app, stage, self.colors, &self.palette, lyrics);
    }
}
