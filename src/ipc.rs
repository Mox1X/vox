use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::Deserialize;
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, BufReader},
    net::UnixStream,
    sync::watch,
};

const MAX_FRAME_BYTES: usize = 64 * 1024;
const RETRY_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackMode {
    Loading,
    Playing,
    Paused,
    Stopped,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct TrackMetadata {
    pub path: PathBuf,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct PlaybackState {
    #[serde(rename = "state")]
    pub mode: PlaybackMode,
    pub playback_id: Option<u64>,
    pub track: Option<TrackMetadata>,
    pub position_ms: Option<u64>,
    pub duration_ms: Option<u64>,
}

#[derive(Deserialize)]
struct Frame {
    version: u8,
    #[serde(rename = "type")]
    kind: String,
    #[serde(flatten)]
    state: PlaybackState,
}

#[derive(Clone, Debug)]
pub enum Feed {
    Disconnected,
    AwaitingSnapshot,
    Snapshot {
        generation: u64,
        received_at: Instant,
        playback: PlaybackState,
    },
}

pub async fn subscribe(path: &Path, updates: watch::Sender<Feed>) {
    let mut generation = 0;
    loop {
        if let Ok(stream) = UnixStream::connect(path).await {
            generation += 1;
            if updates.send(Feed::AwaitingSnapshot).is_err() {
                break;
            }
            let connection = read_connection(stream, generation, &updates);
            tokio::select! {
                _ = updates.closed() => break,
                _ = connection => {}
            }
            if updates.send(Feed::Disconnected).is_err() {
                break;
            }
        }
        tokio::select! {
            _ = updates.closed() => break,
            _ = tokio::time::sleep(RETRY_INTERVAL) => {}
        }
    }
}

async fn read_connection(
    stream: UnixStream,
    generation: u64,
    updates: &watch::Sender<Feed>,
) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut bytes = Vec::new();
    while read_line(&mut reader, &mut bytes).await? {
        let received_at = Instant::now();
        let frame: Frame = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        let playback = frame.state;
        if frame.version != 1 || frame.kind != "now_playing" || !valid_snapshot(&playback) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid now-playing snapshot",
            ));
        }
        if updates
            .send(Feed::Snapshot {
                generation,
                received_at,
                playback,
            })
            .is_err()
        {
            break;
        }
    }
    Ok(())
}

fn valid_snapshot(state: &PlaybackState) -> bool {
    let has_track = state.track.as_ref().is_some_and(|t| t.path.is_absolute());
    let has_time = state.position_ms.is_some() || state.duration_ms.is_some();
    match state.mode {
        PlaybackMode::Stopped => state.playback_id.is_none() && state.track.is_none() && !has_time,
        PlaybackMode::Loading => state.playback_id.is_some() && has_track && !has_time,
        PlaybackMode::Playing | PlaybackMode::Paused => state.playback_id.is_some() && has_track,
    }
}

async fn read_line(
    reader: &mut (impl AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
) -> io::Result<bool> {
    line.clear();
    loop {
        let bytes = reader.fill_buf().await?;
        if bytes.is_empty() {
            return if line.is_empty() {
                Ok(false)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        let newline = bytes.iter().position(|&byte| byte == b'\n');
        let count = newline.unwrap_or(bytes.len());
        if line.len() + count > MAX_FRAME_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "now-playing frame exceeds 64 KiB",
            ));
        }
        line.extend_from_slice(&bytes[..count]);
        reader.consume(count + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(true);
        }
    }
}
