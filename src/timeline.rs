use std::{
    ops::Range,
    time::{Duration, Instant},
};

use crate::{ipc::PlaybackMode, lyrics::LyricLine};

const MAX_PROJECTION_MS: u64 = 250;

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
                let elapsed = now.saturating_duration_since(self.received_at).as_millis();
                let projected =
                    position.saturating_add(elapsed.min(MAX_PROJECTION_MS.into()) as u64);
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
