use std::ops::{Range, RangeInclusive};

use ratatui::layout::Rect;
use vox::{app::PlaybackKey, timeline::Timeline};

use super::text::{Row, clean, wrap};

const CONTEXT_ROWS: usize = 5;

pub(super) struct Stage {
    pub header: Rect,
    pub body: Rect,
}

impl Stage {
    pub fn new(area: Rect) -> Self {
        let width = area.width.min(72);
        let x = area.x + (area.width - width) / 2;
        let header = u16::from(area.height > 3);
        let gap = u16::from(area.height >= 10);
        Self {
            header: Rect::new(x, area.y, width, header),
            body: Rect::new(x, area.y + header + gap, width, area.height - header - gap),
        }
    }
}

pub(super) struct LyricsLayout {
    pub key: PlaybackKey,
    pub width: u16,
    rows: Vec<(usize, Row)>,
    groups: Vec<Range<usize>>,
}

pub(super) struct PlacedRow<'a> {
    pub offset: u16,
    pub group: usize,
    pub row: &'a Row,
    pub distance: f64,
    pub in_context: bool,
}

impl LyricsLayout {
    pub fn new(key: PlaybackKey, width: u16, timeline: &Timeline) -> Self {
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

    pub fn anchor(&self, active: Option<usize>, height: u16) -> (i64, RangeInclusive<i64>) {
        let Some(group) = self.groups.get(active.unwrap_or(0)) else {
            return (0, 0..=0);
        };
        let first = group.start as i64;
        let center = center_row(height);
        let last_visible = i64::from(height.saturating_sub(1)) - center;
        let group_center = (group.len() / 2) as i64;
        let last = group.end.saturating_sub(1) as i64;
        let latest_anchor = first + center;
        (
            first + group_center.min(center),
            (last - last_visible).min(latest_anchor)..=latest_anchor,
        )
    }

    pub fn visible(
        &self,
        active: Option<usize>,
        height: u16,
        anchor: i64,
        shade_anchor: f64,
    ) -> impl Iterator<Item = PlacedRow<'_>> {
        let start = anchor - center_row(height);
        let context = self.groups.get(active.unwrap_or(0)).map(|group| {
            group.start.saturating_sub(CONTEXT_ROWS)..group.end.saturating_add(CONTEXT_ROWS)
        });
        (0..height).filter_map(move |offset| {
            let index = usize::try_from(start + i64::from(offset)).ok()?;
            let (group, row) = self.rows.get(index)?;
            Some(PlacedRow {
                offset,
                group: *group,
                row,
                distance: (index as f64 - shade_anchor).abs(),
                in_context: context.as_ref().is_some_and(|range| range.contains(&index)),
            })
        })
    }
}

fn center_row(height: u16) -> i64 {
    i64::from(height.saturating_sub(1) / 2)
}
