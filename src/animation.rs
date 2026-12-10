use std::{
    ops::RangeInclusive,
    time::{Duration, Instant},
};

const DURATION: Duration = Duration::from_millis(180);
const FRAME_INTERVAL: Duration = Duration::from_nanos(16_666_667);
const INITIAL_FOCUS: f64 = 0.72;

#[derive(Clone, Copy)]
pub struct Frame {
    pub anchor: f64,
    pub focus: f64,
    pub outgoing: Option<(usize, f64)>,
}

struct Transition {
    start: Instant,
    next_frame: Instant,
    from: f64,
    outgoing: Option<(usize, f64)>,
}

#[derive(Default)]
pub struct Animation {
    group: Option<usize>,
    target: f64,
    transition: Option<Transition>,
}

impl Animation {
    pub fn update(
        &mut self,
        now: Instant,
        group: Option<usize>,
        target: f64,
        visible_anchor: RangeInclusive<f64>,
        follow_playback: bool,
    ) -> bool {
        if follow_playback && self.group == group && self.target == target {
            return false;
        }
        let previous = self.sample(now);
        let sequential =
            group.is_some_and(|group| self.group.map_or(group == 0, |old| group == old + 1));
        let transition = (follow_playback && sequential).then(|| Transition {
            start: now,
            next_frame: now,
            from: previous
                .anchor
                .clamp(*visible_anchor.start(), *visible_anchor.end()),
            outgoing: self.group.map(|group| (group, previous.focus)),
        });
        let changed = self.group != group || self.target != target || self.transition.is_some();
        self.group = group;
        self.target = target;
        self.transition = transition;
        changed
    }

    pub fn sample(&self, now: Instant) -> Frame {
        match &self.transition {
            Some(t) => {
                let time =
                    now.saturating_duration_since(t.start).as_secs_f64() / DURATION.as_secs_f64();
                let progress = 1.0 - (1.0 - time.min(1.0)).powi(3);
                Frame {
                    anchor: t.from + (self.target - t.from) * progress,
                    focus: INITIAL_FOCUS + (1.0 - INITIAL_FOCUS) * progress,
                    outgoing: t
                        .outgoing
                        .map(|(group, focus)| (group, focus * (1.0 - progress))),
                }
            }
            None => Frame {
                anchor: self.target,
                focus: 1.0,
                outgoing: None,
            },
        }
    }

    pub fn next_frame(&self) -> Option<Instant> {
        self.transition.as_ref().map(|t| t.next_frame)
    }

    pub fn frame_drawn(&mut self, now: Instant) {
        if let Some(t) = &mut self.transition {
            let end = t.start + DURATION;
            if now >= end {
                self.transition = None;
            } else {
                t.next_frame = (now + FRAME_INTERVAL).min(end);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transition_finishes_and_retargets_from_the_current_position() {
        let now = Instant::now();
        let halfway = now + DURATION / 2;
        let bounds = 0.0..=10.0;
        let mut animation = Animation::default();
        animation.update(now, Some(0), 0.0, bounds.clone(), false);
        assert!(animation.update(now, Some(1), 2.0, bounds.clone(), true));
        assert_eq!(animation.sample(now).anchor, 0.0);
        assert_eq!(animation.next_frame(), Some(now));
        animation.frame_drawn(now);
        assert_eq!(animation.next_frame(), Some(now + FRAME_INTERVAL));
        let partial = animation.sample(halfway);
        assert!((0.0..2.0).contains(&partial.anchor));
        assert!(partial.focus > INITIAL_FOCUS);
        assert!(partial.outgoing.unwrap().1 < 1.0);
        animation.update(halfway, Some(2), 4.0, bounds, true);
        assert_eq!(animation.sample(halfway).anchor, partial.anchor);
        assert_eq!(animation.sample(halfway).outgoing, Some((1, partial.focus)));
        let end = halfway + DURATION;
        assert_eq!(animation.sample(end).anchor, 4.0);
        animation.frame_drawn(end);
        assert_eq!(animation.next_frame(), None);
    }

    #[test]
    fn snaps_on_nonsequential_changes_and_when_playback_is_interrupted() {
        let now = Instant::now();
        let bounds = 0.0..=10.0;
        let mut animation = Animation::default();
        animation.update(now, Some(0), 0.0, bounds.clone(), false);
        animation.update(now, Some(3), 3.0, bounds.clone(), true);
        assert_eq!(animation.sample(now).anchor, 3.0);
        assert_eq!(animation.next_frame(), None);
        animation.update(now, Some(2), 2.0, bounds.clone(), true);
        assert_eq!(animation.sample(now).anchor, 2.0);
        animation.update(now, Some(3), 3.0, bounds.clone(), true);
        assert!(animation.next_frame().is_some());
        animation.update(now, Some(3), 3.0, bounds, false);
        assert_eq!(animation.sample(now).anchor, 3.0);
        assert_eq!(animation.next_frame(), None);
    }
}
