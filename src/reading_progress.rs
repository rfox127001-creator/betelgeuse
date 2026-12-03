use std::time::{Duration, Instant};

#[derive(Default)]
pub struct JumpHistory {
    pub back_stack: Vec<usize>,
    pub forward_stack: Vec<usize>,
}

impl JumpHistory {
    pub fn jump(&mut self, from: usize, to: usize) {
        if from != to {
            self.back_stack.push(from);
            self.forward_stack.clear();
        }
    }

    pub fn step(&mut self, from: usize, forward: bool) -> Option<usize> {
        let (source, destination) = if forward {
            (&mut self.forward_stack, &mut self.back_stack)
        } else {
            (&mut self.back_stack, &mut self.forward_stack)
        };
        // Ordinary scrolling or page turns may already have reached the last jump target.
        while let Some(page) = source.pop() {
            if page != from {
                destination.push(from);
                return Some(page);
            }
        }
        None
    }
}

const IDLE_AFTER: Duration = Duration::from_secs(5 * 60);

pub struct ReadingClock {
    last_tick: Instant,
    last_activity: Instant,
    active: bool,
    pub session: Duration,
    pub at_location: Duration,
    pub eye_rest: Duration,
    unrecorded: Duration,
}

impl ReadingClock {
    pub fn new(now: Instant) -> Self {
        Self {
            last_tick: now,
            last_activity: now,
            active: false,
            session: Duration::ZERO,
            at_location: Duration::ZERO,
            eye_rest: Duration::ZERO,
            unrecorded: Duration::ZERO,
        }
    }

    pub fn tick(&mut self, now: Instant, active: bool, activity: bool) -> u64 {
        if active && self.active {
            let active_until = now.min(self.last_activity + IDLE_AFTER);
            let delta = active_until.saturating_duration_since(self.last_tick);
            self.session += delta;
            self.at_location += delta;
            self.eye_rest += delta;
            self.unrecorded += delta;
        }
        if activity || (active && !self.active) {
            self.last_activity = now;
        }
        self.active = active;
        self.last_tick = now;
        let seconds = self.unrecorded.as_secs();
        self.unrecorded -= Duration::from_secs(seconds);
        seconds
    }

    pub fn switch_book(&mut self, now: Instant) {
        self.at_location = Duration::ZERO;
        self.unrecorded = Duration::ZERO;
        self.last_activity = now;
        self.last_tick = now;
        self.active = true;
    }

    pub fn turn(&mut self, from: usize, to: usize, sequential: bool) -> Option<u64> {
        if from == to {
            return None;
        }
        let dwell = std::mem::take(&mut self.at_location).as_secs();
        (sequential && to == from.saturating_add(1) && dwell >= 15).then_some(dwell)
    }
}

pub fn read_fraction(last: usize, count: usize) -> f32 {
    if count == 0 {
        0.0
    } else {
        last.min(count) as f32 / count as f32
    }
}

pub fn chapter_eta_seconds(remaining_pages: f64, pace_seconds: u64, pace_pages: u64) -> u64 {
    let seconds_per_page = if pace_pages == 0 {
        90.0
    } else {
        (pace_seconds as f64 / pace_pages as f64).clamp(15.0, 600.0)
    };
    (remaining_pages.max(0.0) * seconds_per_page).ceil() as u64
}

pub fn chapter_last_page(
    page: usize,
    page_count: usize,
    next_sections: impl Iterator<Item = usize>,
) -> usize {
    next_sections
        .filter(|&next| next > page)
        .min()
        .map_or(page_count, |next| (next - 1).min(page_count))
}

pub fn short_duration(seconds: u64, round_up: bool) -> String {
    let minutes = if round_up {
        seconds.div_ceil(60)
    } else {
        seconds / 60
    };
    if minutes < 60 {
        format!("{minutes}m")
    } else {
        format!("{}h {}m", minutes / 60, minutes % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_forward_and_new_jump_branch_without_duplicates() {
        let mut history = JumpHistory::default();
        history.jump(2, 10);
        history.jump(10, 20);
        assert_eq!(history.step(20, false), Some(10));
        assert_eq!(history.step(10, false), Some(2));
        assert_eq!(history.step(2, true), Some(10));
        history.jump(10, 10);
        assert_eq!(history.forward_stack, [20]);
        history.jump(10, 33);
        assert!(history.forward_stack.is_empty());
        assert_eq!(history.step(33, false), Some(10));
    }

    #[test]
    fn estimates_to_next_chapter_at_measured_or_default_pace() {
        assert_eq!(read_fraction(38, 100), 0.38);
        assert_eq!(read_fraction(30, 0), 0.0);
        assert_eq!(read_fraction(12, 10), 1.0);
        let last = chapter_last_page(8, 40, [1, 8, 8, 15, 23].into_iter());
        assert_eq!(last, 14);
        assert_eq!(chapter_eta_seconds((last - 8) as f64, 0, 0), 540);
        assert_eq!(chapter_eta_seconds(6.0, 240, 2), 720);
        assert_eq!(chapter_eta_seconds(0.0, 240, 2), 0);
    }

    #[test]
    fn reading_clock_pauses_when_unfocused_idle_or_on_the_shelf() {
        let start = Instant::now();
        let mut clock = ReadingClock::new(start);
        clock.switch_book(start);
        assert_eq!(clock.tick(start + Duration::from_secs(20), true, false), 20);
        assert_eq!(clock.turn(1, 2, true), Some(20));
        assert_eq!(clock.tick(start + Duration::from_secs(21), false, false), 0);
        assert_eq!(clock.tick(start + Duration::from_secs(35), true, false), 0);
        assert_eq!(
            clock.tick(start + Duration::from_secs(400), true, false),
            300
        );
        assert_eq!(
            clock.tick(start + Duration::from_secs(401), false, false),
            0
        );
        assert_eq!(clock.session, Duration::from_secs(320));
        assert_eq!(clock.turn(2, 10, false), None);
    }
}
