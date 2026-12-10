use std::{fmt, future::Future, io, pin::Pin};

use crate::ipc::TrackMetadata;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LyricLine {
    pub start_ms: u64,
    pub text: String,
}

#[derive(Debug)]
pub enum LyricsError {
    NoTimedLines,
}

impl fmt::Display for LyricsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoTimedLines => f.write_str("No timed lyrics found"),
        }
    }
}

impl std::error::Error for LyricsError {}

pub type ProviderError = Box<dyn std::error::Error + Send + Sync>;
pub type LyricsResult = Result<Option<Vec<LyricLine>>, ProviderError>;
pub type LyricsFuture<'a> = Pin<Box<dyn Future<Output = LyricsResult> + Send + 'a>>;

pub trait LyricsProvider: Send + Sync {
    fn load<'a>(&'a self, track: &'a TrackMetadata) -> LyricsFuture<'a>;
}

pub struct SidecarLrc;

impl LyricsProvider for SidecarLrc {
    fn load<'a>(&'a self, track: &'a TrackMetadata) -> LyricsFuture<'a> {
        Box::pin(async move {
            let path = track.path.with_extension("lrc");
            match tokio::fs::metadata(&path).await {
                Ok(metadata) if metadata.is_file() => {}
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "LRC sidecar must be a regular file",
                    )
                    .into());
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error.into()),
            }
            match tokio::fs::read_to_string(path).await {
                Ok(text) => Ok(Some(parse_lrc(&text)?)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.into()),
            }
        })
    }
}

pub fn parse_lrc(text: &str) -> Result<Vec<LyricLine>, LyricsError> {
    let mut lines = Vec::new();
    let mut offset = 0i64;
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let mut rest = raw.trim();
        if let Some(value) = rest
            .strip_prefix("[offset:")
            .and_then(|tag| tag.strip_suffix(']'))
            .and_then(|value| value.trim().parse::<i64>().ok())
        {
            offset = value;
            continue;
        }

        let mut times = Vec::new();
        while let Some((tag, tail)) = rest.strip_prefix('[').and_then(|line| line.split_once(']')) {
            let Some(time) = timestamp_ms(tag) else {
                break;
            };
            times.push(time);
            rest = tail.trim_start();
        }
        lines.extend(times.into_iter().map(|start_ms| LyricLine {
            start_ms,
            text: rest.to_owned(),
        }));
    }
    for line in &mut lines {
        line.start_ms = if offset >= 0 {
            line.start_ms.saturating_sub(offset.unsigned_abs())
        } else {
            line.start_ms.saturating_add(offset.unsigned_abs())
        };
    }
    if lines.is_empty() {
        return Err(LyricsError::NoTimedLines);
    }
    Ok(lines)
}

fn timestamp_ms(tag: &str) -> Option<u64> {
    let (minutes, rest) = tag.split_once(':')?;
    let (seconds, fraction) = rest.split_once('.').unwrap_or((rest, ""));
    let minutes = digits(minutes)?;
    let seconds = digits(seconds)?;
    if seconds >= 60 {
        return None;
    }
    let fraction = match fraction.len() {
        0 if !rest.contains('.') => 0,
        1 => digits(fraction)? * 100,
        2 => digits(fraction)? * 10,
        3 => digits(fraction)?,
        _ => return None,
    };
    minutes
        .checked_mul(60_000)?
        .checked_add(seconds * 1_000 + fraction)
}

fn digits(value: &str) -> Option<u64> {
    if value.bytes().all(|byte| byte.is_ascii_digit()) {
        value.parse().ok()
    } else {
        None
    }
}
