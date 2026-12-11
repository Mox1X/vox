use std::{
    ops::RangeInclusive,
    time::{Duration, Instant},
};

const DURATION: Duration = Duration::from_millis(180);
const FRAME_INTERVAL: Duration = Duration::from_nanos(16_666_667);
const INITIAL_FOCUS: f64 = 0.35;

#[derive(Clone, Copy)]
struct Fade {
    start: Instant,
    from: f64,
    to: f64,
}

impl Fade {
    fn value(self, now: Instant) -> f64 {
        let t = now.saturating_duration_since(self.start).as_secs_f64() / DURATION.as_secs_f64();
        let t = t.min(1.0);
        let progress = t * t * (3.0 - 2.0 * t);
        self.from + (self.to - self.from) * progress
    }

    fn end(self) -> Instant {
        self.start + DURATION
    }
}

pub struct Frame<'a> {
    pub anchor: i64,
    pub shade_anchor: f64,
    animation: &'a Animation,
    now: Instant,
}

impl Frame<'_> {
    pub fn focus(&self, group: usize) -> f64 {
        self.animation.focus(group, self.now)
    }

    pub fn is_active(&self, group: usize) -> bool {
        self.animation.group == Some(group)
    }
}

pub struct Animation {
    color: bool,
    group: Option<usize>,
    target: i64,
    shift: Option<(Instant, i64)>,
    shading: Option<Fade>,
    rising: Option<Fade>,
    falling: Vec<(usize, Fade)>,
    color_frame: Option<Instant>,
}

impl Animation {
    pub fn new(color: bool) -> Self {
        Self {
            color,
            group: None,
            target: 0,
            shift: None,
            shading: None,
            rising: None,
            falling: Vec::new(),
            color_frame: None,
        }
    }

    pub fn update(
        &mut self,
        now: Instant,
        group: Option<usize>,
        target: i64,
        visible_anchor: RangeInclusive<i64>,
        follow_playback: bool,
    ) -> bool {
        let changed = self.group != group || self.target != target;
        if follow_playback && !changed {
            return false;
        }

        let adjacent = match (self.group, group) {
            (Some(old), Some(new)) => old.abs_diff(new) == 1,
            (None, Some(0)) | (Some(0), None) => true,
            _ => false,
        };
        if !follow_playback || !adjacent {
            let transitioning = self.next_frame().is_some();
            self.shift = None;
            self.shading = None;
            self.rising = None;
            self.falling.clear();
            self.color_frame = None;
            self.group = group;
            self.target = target;
            return changed || transitioning;
        }

        let previous = self.sample(now);
        let from = previous.anchor;
        let shade_from = previous.shade_anchor;
        self.shift = (from != target && visible_anchor.contains(&from))
            .then_some((now + DURATION / 2, from));
        if self.color {
            self.shading = Some(Fade {
                start: now,
                from: shade_from,
                to: target as f64,
            });
            self.retarget_focus(group, now);
        }
        self.group = group;
        self.target = target;
        true
    }

    fn retarget_focus(&mut self, group: Option<usize>, now: Instant) {
        self.falling.retain(|(_, fade)| now < fade.end());
        let returning = self.falling.iter().position(|(old, _)| Some(*old) == group);
        let initial = returning.map_or(INITIAL_FOCUS, |index| {
            self.falling.swap_remove(index).1.value(now)
        });
        if let Some(old) = self.group {
            let from = self.focus(old, now);
            self.falling.push((
                old,
                Fade {
                    start: now,
                    from,
                    to: 0.0,
                },
            ));
        }
        self.rising = group.map(|_| Fade {
            start: now,
            from: initial,
            to: 1.0,
        });
        self.color_frame = Some(now);
    }

    fn focus(&self, group: usize, now: Instant) -> f64 {
        if self.group == Some(group) {
            return self.rising.map_or(1.0, |fade| fade.value(now));
        }
        self.falling
            .iter()
            .find(|(old, _)| *old == group)
            .map_or(0.0, |(_, fade)| fade.value(now))
    }

    pub fn sample(&self, now: Instant) -> Frame<'_> {
        let anchor = self
            .shift
            .filter(|(at, _)| now < *at)
            .map_or(self.target, |(_, from)| from);
        Frame {
            anchor,
            shade_anchor: self
                .shading
                .map_or(self.target as f64, |fade| fade.value(now)),
            animation: self,
            now,
        }
    }

    pub fn next_frame(&self) -> Option<Instant> {
        self.color_frame
            .into_iter()
            .chain(self.shift.map(|(at, _)| at))
            .min()
    }

    pub fn frame_drawn(&mut self, now: Instant) {
        if self.shift.is_some_and(|(at, _)| now >= at) {
            self.shift = None;
        }
        if self.rising.is_some_and(|fade| now >= fade.end()) {
            self.rising = None;
        }
        if self.shading.is_some_and(|fade| now >= fade.end()) {
            self.shading = None;
        }
        self.falling.retain(|(_, fade)| now < fade.end());
        let next_end = self
            .rising
            .into_iter()
            .chain(self.falling.iter().map(|(_, fade)| *fade))
            .map(Fade::end)
            .min();
        self.color_frame = next_end.map(|end| (now + FRAME_INTERVAL).min(end));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_transfers_smoothly_and_the_viewport_shifts_once_at_midpoint() {
        let now = Instant::now();
        let midpoint = now + DURATION / 2;
        let end = now + DURATION;
        let mut animation = Animation::new(true);
        animation.update(now, Some(0), 0, 0..=10, false);
        animation.update(now, Some(1), 2, 0..=10, true);

        let start = animation.sample(now);
        assert!(start.is_active(1));
        assert_eq!(
            (start.anchor, start.focus(0), start.focus(1)),
            (0, 1.0, 0.35)
        );
        assert_eq!(
            animation.sample(midpoint - Duration::from_millis(1)).anchor,
            0
        );
        let middle = animation.sample(midpoint);
        assert_eq!(middle.shade_anchor, 1.0);
        assert_eq!(
            (middle.anchor, middle.focus(0), middle.focus(1)),
            (2, 0.5, 0.675)
        );
        animation.frame_drawn(now);
        assert_eq!(animation.next_frame(), Some(now + FRAME_INTERVAL));
        let settled = animation.sample(end);
        assert_eq!(
            (settled.anchor, settled.focus(0), settled.focus(1)),
            (2, 0.0, 1.0)
        );
        animation.frame_drawn(end);
        assert_eq!(animation.next_frame(), None);
    }

    #[test]
    fn a_fast_handoff_preserves_existing_fades_including_a_return_to_the_prior_phrase() {
        let now = Instant::now();
        let mid = now + DURATION / 3;
        let mut animation = Animation::new(true);
        animation.update(now, Some(0), 0, 0..=10, false);
        animation.update(now, Some(1), 1, 0..=10, true);
        let current = animation.sample(mid);
        let (first, second) = (current.focus(0), current.focus(1));
        animation.update(mid, Some(2), 2, 0..=10, true);
        assert_eq!(animation.sample(mid).focus(0), first);
        assert_eq!(animation.sample(mid).focus(1), second);
        let later = mid + Duration::from_millis(20);
        let fading = animation.sample(later).focus(1);
        animation.update(later, Some(1), 1, 0..=10, true);
        assert_eq!(animation.sample(later).focus(1), fading);
        assert_eq!(animation.sample(now + DURATION).focus(0), 0.0);
    }

    #[test]
    fn plain_mode_schedules_only_the_single_visible_shift() {
        let now = Instant::now();
        let shift = now + DURATION / 2;
        let mut animation = Animation::new(false);
        animation.update(now, Some(0), 0, 0..=10, false);
        animation.update(now, Some(1), 2, 0..=10, true);
        animation.frame_drawn(now);
        assert_eq!(animation.next_frame(), Some(shift));
        assert_eq!(animation.sample(shift).anchor, 2);
        animation.frame_drawn(shift);
        assert_eq!(animation.next_frame(), None);
    }

    #[test]
    fn an_offscreen_phrase_shifts_immediately_and_a_discontinuity_clears_fades() {
        let now = Instant::now();
        let mut animation = Animation::new(true);
        animation.update(now, Some(0), 0, 0..=3, false);
        animation.update(now, Some(1), 5, 4..=8, true);
        assert_eq!(animation.sample(now).anchor, 5);
        assert!(animation.next_frame().is_some());
        animation.update(now, Some(1), 5, 4..=8, false);
        assert_eq!(animation.sample(now).focus(0), 0.0);
        assert_eq!(animation.sample(now).focus(1), 1.0);
        assert_eq!(animation.next_frame(), None);
    }
}
