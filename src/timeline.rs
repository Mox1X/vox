use std::{
    ops::Range,
    time::{Duration, Instant},
};

use crate::{
    ipc::{Feed, PlaybackMode},
    lyrics::LyricLine,
};

const MAX_PROJECTION_MS: u64 = 250;
const BACKWARD_JITTER_MS: u64 = 80;
const FORWARD_SEEK_MARGIN_MS: u64 = 250;

#[derive(Clone, Copy)]
pub struct PlaybackObservation {
    mode: PlaybackMode,
    received_at: Instant,
    position_ms: u64,
}

impl PlaybackObservation {
    pub fn from_feed(feed: &Feed) -> Option<Self> {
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
            position_ms: playback.position_ms?,
        })
    }

    pub fn follows(self, previous: Self) -> bool {
        if self.mode != PlaybackMode::Playing || previous.mode != PlaybackMode::Playing {
            return false;
        }
        let expected = project(previous.position_ms, previous.received_at, self.received_at);
        self.position_ms >= previous.position_ms.saturating_sub(BACKWARD_JITTER_MS)
            && self.position_ms <= expected.saturating_add(FORWARD_SEEK_MARGIN_MS)
    }
}

fn project(position_ms: u64, received_at: Instant, now: Instant) -> u64 {
    let elapsed = now.saturating_duration_since(received_at).as_millis();
    position_ms.saturating_add(elapsed.min(MAX_PROJECTION_MS.into()) as u64)
}

#[derive(Debug)]
pub struct Timeline {
    lines: Vec<LyricLine>,
    groups: Vec<Range<usize>>,
}

impl Timeline {
    pub fn new(mut lines: Vec<LyricLine>) -> Self {
        lines.sort_by_key(|line| line.start_ms);
        let mut start = 0;
        let groups = lines
            .chunk_by(|a, b| a.start_ms == b.start_ms)
            .map(|group| {
                let end = start + group.len();
                let range = start..end;
                start = end;
                range
            })
            .collect();
        Self { lines, groups }
    }

    pub fn lines(&self) -> &[LyricLine] {
        &self.lines
    }

    pub fn active_group(&self, position_ms: u64) -> Option<usize> {
        self.groups
            .partition_point(|group| self.lines[group.start].start_ms <= position_ms)
            .checked_sub(1)
    }

    pub fn group_range(&self, index: usize) -> Option<Range<usize>> {
        self.groups.get(index).cloned()
    }

    pub fn next_group_start(&self, active: Option<usize>) -> Option<u64> {
        let group = self.groups.get(active.map_or(0, |index| index + 1))?;
        Some(self.lines[group.start].start_ms)
    }
}

#[derive(Debug)]
pub(crate) struct PlaybackClock {
    pub mode: PlaybackMode,
    pub received_at: Instant,
    pub position_ms: Option<u64>,
    pub duration_ms: Option<u64>,
}

impl PlaybackClock {
    pub fn position_at(&self, now: Instant) -> Option<u64> {
        let position = self.position_ms?;
        match self.mode {
            PlaybackMode::Playing => {
                let projected = project(position, self.received_at, now);
                Some(projected.min(self.duration_ms.unwrap_or(u64::MAX)))
            }
            PlaybackMode::Paused => Some(position),
            PlaybackMode::Loading | PlaybackMode::Stopped => None,
        }
    }

    pub fn deadline_for(&self, position_ms: u64) -> Option<Instant> {
        let base = self.position_ms?;
        if self.mode != PlaybackMode::Playing
            || self.duration_ms.is_some_and(|end| position_ms > end)
        {
            return None;
        }
        let delta = position_ms.checked_sub(base)?;
        if delta > MAX_PROJECTION_MS {
            return None;
        }
        self.received_at.checked_add(Duration::from_millis(delta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observations_allow_jitter_and_use_the_clock_projection_for_forward_seeks() {
        let now = Instant::now();
        let playing = |position_ms, delay| PlaybackObservation {
            mode: PlaybackMode::Playing,
            received_at: now + Duration::from_millis(delay),
            position_ms,
        };
        let previous = playing(1_000, 0);
        assert!(playing(920, 100).follows(previous));
        assert!(!playing(919, 100).follows(previous));
        assert!(playing(1_350, 100).follows(previous));
        assert!(!playing(1_351, 100).follows(previous));
        assert!(playing(1_500, 2_000).follows(previous));
        assert!(!playing(1_501, 2_000).follows(previous));
        assert!(
            !PlaybackObservation {
                mode: PlaybackMode::Paused,
                ..previous
            }
            .follows(previous)
        );
    }
}
