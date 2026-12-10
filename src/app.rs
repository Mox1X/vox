use std::time::Instant;

use crate::{
    ipc::{Feed, PlaybackMode, TrackMetadata},
    lyrics::{LyricsResult, ProviderError},
    timeline::{PlaybackClock, Timeline},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlaybackKey {
    generation: u64,
    playback_id: u64,
}

impl PlaybackKey {
    fn from_feed(feed: &Feed) -> Option<Self> {
        match feed {
            Feed::Snapshot {
                generation,
                playback,
                ..
            } => Some(Self {
                generation: *generation,
                playback_id: playback.playback_id?,
            }),
            _ => None,
        }
    }
}

pub struct LyricsRequest {
    pub key: PlaybackKey,
    pub track: TrackMetadata,
}

pub struct FeedUpdate {
    pub redraw: bool,
    pub request: Option<LyricsRequest>,
}

#[derive(Debug)]
pub enum LyricsStatus {
    Waiting,
    Loading,
    Missing,
    Failed(ProviderError),
    Ready(Timeline),
}

pub struct App {
    feed: Feed,
    lyrics: LyricsStatus,
    active: Option<usize>,
}

impl Default for App {
    fn default() -> Self {
        Self {
            feed: Feed::Disconnected,
            lyrics: LyricsStatus::Waiting,
            active: None,
        }
    }
}

impl App {
    pub fn feed(&self) -> &Feed {
        &self.feed
    }

    pub fn lyrics(&self) -> &LyricsStatus {
        &self.lyrics
    }

    pub fn active_group(&self) -> Option<usize> {
        self.active
    }

    pub fn playback_key(&self) -> Option<PlaybackKey> {
        PlaybackKey::from_feed(&self.feed)
    }

    pub fn apply_feed(&mut self, feed: Feed) -> FeedUpdate {
        let key = PlaybackKey::from_feed(&feed);
        let key_changed = self.playback_key() != key;
        let redraw = key_changed
            || match (&self.feed, &feed) {
                (Feed::Snapshot { playback: old, .. }, Feed::Snapshot { playback: new, .. }) => {
                    old.mode != new.mode || old.track != new.track
                }
                (Feed::Disconnected, Feed::Disconnected)
                | (Feed::AwaitingSnapshot, Feed::AwaitingSnapshot) => false,
                _ => true,
            };
        if key_changed {
            self.lyrics = LyricsStatus::Waiting;
            self.active = None;
        }
        let request = match (&feed, key, &self.lyrics) {
            (Feed::Snapshot { playback, .. }, Some(key), LyricsStatus::Waiting)
                if matches!(playback.mode, PlaybackMode::Playing | PlaybackMode::Paused) =>
            {
                playback.track.clone().map(|track| {
                    self.lyrics = LyricsStatus::Loading;
                    LyricsRequest { key, track }
                })
            }
            _ => None,
        };
        self.feed = feed;
        FeedUpdate {
            redraw: redraw || request.is_some(),
            request,
        }
    }

    pub fn finish_lyrics(&mut self, key: PlaybackKey, result: LyricsResult) -> bool {
        if self.playback_key() != Some(key) || !matches!(self.lyrics, LyricsStatus::Loading) {
            return false;
        }
        self.lyrics = match result {
            Ok(Some(lines)) if !lines.is_empty() => LyricsStatus::Ready(Timeline::new(lines)),
            Ok(_) => LyricsStatus::Missing,
            Err(error) => LyricsStatus::Failed(error),
        };
        true
    }

    pub fn refresh_active(&mut self, now: Instant) -> bool {
        let active = match (
            &self.lyrics,
            self.clock().and_then(|clock| clock.position_at(now)),
        ) {
            (LyricsStatus::Ready(timeline), Some(position)) => timeline.active_group(position),
            _ => None,
        };
        let previous = std::mem::replace(&mut self.active, active);
        previous != active
    }

    pub fn next_redraw(&self) -> Option<Instant> {
        let LyricsStatus::Ready(timeline) = &self.lyrics else {
            return None;
        };
        let timestamp = timeline.next_group_start(self.active)?;
        self.clock()?.deadline_for(timestamp)
    }

    fn clock(&self) -> Option<PlaybackClock> {
        let Feed::Snapshot {
            received_at,
            playback,
            ..
        } = &self.feed
        else {
            return None;
        };
        Some(PlaybackClock {
            mode: playback.mode,
            received_at: *received_at,
            position_ms: playback.position_ms,
            duration_ms: playback.duration_ms,
        })
    }
}
