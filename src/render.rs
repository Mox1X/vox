mod layout;
mod palette;
mod scene;
mod text;

#[cfg(test)]
mod tests;

use std::borrow::Cow;

use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use vox::{
    app::{App, LyricsStatus},
    ipc::{Feed, PlaybackMode, TrackMetadata},
};

use layout::{PlacedRow, Stage};
pub use palette::{ColorMode, Palette};
use scene::LyricsView;
pub use scene::Scene;
use text::{clean, wrap};

fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    stage: Stage,
    colors: ColorMode,
    palette: &Palette,
    lyrics: Option<LyricsView<'_>>,
) {
    let area = frame.area();
    let background = colors.background(palette.background);
    if background != Style::default() {
        frame.render_widget(Block::default().style(background), area);
    }
    let metadata = colors.foreground(palette.far);
    let Feed::Snapshot { playback, .. } = app.feed() else {
        let status = match app.feed() {
            Feed::Disconnected => "Waiting for Ormancy Deck",
            _ => "Waiting for playback state",
        };
        message(frame, area, status, metadata);
        return;
    };
    let Some(track) = &playback.track else {
        message(frame, area, "Playback stopped", metadata);
        return;
    };
    draw_header(frame, stage.header, track, playback.mode, metadata);
    match app.lyrics() {
        LyricsStatus::Waiting => message(frame, stage.body, "Loading track", metadata),
        LyricsStatus::Loading => message(frame, stage.body, "Loading lyrics", metadata),
        LyricsStatus::Missing => {
            message(frame, stage.body, "No .lrc file for this track", metadata)
        }
        LyricsStatus::Failed(error) => message(
            frame,
            stage.body,
            &format!("Lyrics unavailable · {error}"),
            metadata,
        ),
        LyricsStatus::Ready(_) => {
            if let Some(lyrics) = lyrics {
                for placed in lyrics.layout.visible(
                    app.active_group(),
                    stage.body.height,
                    lyrics.motion.anchor,
                    lyrics.motion.shade_anchor,
                ) {
                    let focus = lyrics.motion.focus(placed.group);
                    if placed.in_context || focus > 0.0 {
                        let area = Rect::new(
                            stage.body.x,
                            stage.body.y + placed.offset,
                            stage.body.width,
                            1,
                        );
                        let text = lyric_line(
                            &placed,
                            colors,
                            palette,
                            focus,
                            lyrics.motion.is_active(placed.group),
                        );
                        line(frame, area, text);
                    }
                }
            }
        }
    }
}

fn draw_header(
    frame: &mut Frame<'_>,
    area: Rect,
    track: &TrackMetadata,
    mode: PlaybackMode,
    style: Style,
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
        Some(artist) if area.width >= 60 && title.width() + 3 + artist.width() <= title_space => {
            format!("{title} · {artist}{paused}")
        }
        _ if title_space == 0 => text::shorten("Paused", usize::from(area.width)).into_owned(),
        _ => format!("{title}{paused}"),
    };
    line(frame, area, Line::styled(full, style));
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

fn message(frame: &mut Frame<'_>, area: Rect, message: &str, style: Style) {
    if area.is_empty() {
        return;
    }
    let message = clean(message);
    let wrapped = wrap(&message, area.width);
    let height = wrapped.len().min(usize::from(area.height));
    let top = area.y + (area.height - height as u16) / 2;
    for (offset, row) in wrapped.into_iter().take(height).enumerate() {
        let area = Rect::new(area.x, top + offset as u16, area.width, 1);
        line(frame, area, Line::styled(row.text, style));
    }
}

fn lyric_line<'a>(
    placed: &PlacedRow<'a>,
    colors: ColorMode,
    palette: &Palette,
    focus: f64,
    active: bool,
) -> Line<'a> {
    let style = |fraction| {
        let style = colors.foreground(palette.lyric(placed.distance, fraction, focus));
        if active {
            style.add_modifier(Modifier::BOLD)
        } else {
            style
        }
    };
    if focus > 0.0 && colors != ColorMode::Plain {
        let mut column = 0;
        let spans = placed
            .row
            .text
            .graphemes(true)
            .map(|glyph| {
                let fraction =
                    (column as f64 / f64::from(placed.row.width.saturating_sub(1).max(1))).min(1.0);
                column += glyph.width();
                Span::styled(glyph, style(fraction))
            })
            .collect::<Vec<_>>();
        Line::from(spans)
    } else {
        Line::styled(&placed.row.text, style(0.0))
    }
}

fn line(frame: &mut Frame<'_>, area: Rect, text: Line<'_>) {
    frame.render_widget(Paragraph::new(text).centered(), area);
}
