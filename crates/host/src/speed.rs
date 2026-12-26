//! How fast the machine runs: the frames it completes in a second and the host time each of them takes, for the overlay.

use std::time::{Duration, Instant};

/// How often the measured values change.
const REFRESH: Duration = Duration::from_secs(1);
/// The first values after the machine starts, stops or changes speed come sooner.
const FIRST: Duration = Duration::from_millis(250);

/// What the overlay shows about the speed.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Speed {
    /// Machine frames run in a second: 0 while the machine is held, `None` until it has been measured.
    pub fps: Option<f64>,
    /// The rate the machine itself runs at now, in frames a second.
    pub target: f64,
    /// Average host time a machine frame took, in milliseconds: running it, its sound and its picture (run-ahead
    /// included), without the wait for the next frame. `None` when no frame ran.
    pub frame_ms: Option<f64>,
}

/// Measures [`Speed`]; the emulation thread reports every tick to it.
pub(crate) struct SpeedMeter {
    speed: Speed,
    since: Instant,
    refresh: Duration,
    frames: u32,
    work: Duration,
    /// Whether the last tick ran the machine and whether it was fast-forwarding.
    mode: (bool, bool),
}

impl SpeedMeter {
    pub(crate) fn new(now: Instant) -> Self {
        SpeedMeter {
            speed: Speed::default(),
            since: now,
            refresh: FIRST,
            frames: 0,
            work: Duration::ZERO,
            mode: (true, false),
        }
    }

    /// One tick ended at `now`. `work` is the time its machine frame took, `None` if the machine did not run one.
    pub(crate) fn tick(
        &mut self,
        now: Instant,
        work: Option<Duration>,
        fast_forward: bool,
        target: f64,
    ) -> Speed {
        self.speed.target = target;
        let mode = (work.is_some(), fast_forward);
        if mode != self.mode {
            // Do not average over two speeds.
            self.mode = mode;
            self.restart(now, FIRST);
            self.speed.fps = work.is_none().then_some(0.0);
            self.speed.frame_ms = None;
            return self.speed;
        }
        let Some(work) = work else {
            return self.speed;
        };
        self.frames += 1;
        self.work += work;
        let elapsed = now.saturating_duration_since(self.since);
        if elapsed >= self.refresh {
            self.speed.fps = Some(f64::from(self.frames) / elapsed.as_secs_f64());
            self.speed.frame_ms = Some(self.work.as_secs_f64() * 1000.0 / f64::from(self.frames));
            self.restart(now, REFRESH);
        }
        self.speed
    }

    fn restart(&mut self, now: Instant, refresh: Duration) {
        self.since = now;
        self.refresh = refresh;
        self.frames = 0;
        self.work = Duration::ZERO;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `ticks` ticks `period` seconds apart.
    fn run(
        meter: &mut SpeedMeter,
        now: &mut Instant,
        ticks: u32,
        period: f64,
        work: Option<Duration>,
        fast: bool,
        target: f64,
    ) -> Speed {
        let mut speed = Speed::default();
        for _ in 0..ticks {
            *now += Duration::from_secs_f64(period);
            speed = meter.tick(*now, work, fast, target);
        }
        speed
    }

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 0.01)
    }

    #[test]
    fn the_rate_is_that_of_the_frames_run_and_the_time_excludes_the_wait() {
        let work = Some(Duration::from_micros(8300));
        for hz in [50.0, 59.92] {
            let mut now = Instant::now();
            let mut meter = SpeedMeter::new(now);
            assert_eq!(meter.tick(now, work, false, hz).fps, None);
            let speed = run(&mut meter, &mut now, 200, 1.0 / hz, work, false, hz);
            assert!(close(speed.fps, hz), "{speed:?}");
            assert!(close(speed.frame_ms, 8.3), "{speed:?}");
            assert_eq!(speed.target, hz);
        }
        // A host that is too slow runs fewer frames than the machine should.
        let mut now = Instant::now();
        let mut meter = SpeedMeter::new(now);
        let slow = Some(Duration::from_millis(40));
        let speed = run(&mut meter, &mut now, 100, 0.04, slow, false, 50.0);
        assert!(close(speed.fps, 25.0) && close(speed.frame_ms, 40.0));
    }

    #[test]
    fn a_held_machine_runs_no_frames_and_each_speed_is_measured_on_its_own() {
        let work = Some(Duration::from_millis(1));
        let mut now = Instant::now();
        let mut meter = SpeedMeter::new(now);
        run(&mut meter, &mut now, 130, 0.02, work, false, 50.0);
        let held = run(&mut meter, &mut now, 1, 0.02, None, false, 50.0);
        assert_eq!((held.fps, held.frame_ms), (Some(0.0), None), "at once");
        run(&mut meter, &mut now, 500, 0.02, None, false, 50.0);
        // The time it stood still does not count when it goes on.
        let resumed = run(&mut meter, &mut now, 20, 0.02, work, false, 50.0);
        assert!(close(resumed.fps, 50.0), "{resumed:?}");
        let fast = run(&mut meter, &mut now, 150, 0.0025, work, true, 50.0);
        assert!(close(fast.fps, 400.0), "{fast:?}");
        assert_eq!(fast.target, 50.0, "the machine's own rate stays");
    }

    #[test]
    fn the_target_follows_the_machine() {
        let mut now = Instant::now();
        let mut meter = SpeedMeter::new(now);
        let work = Some(Duration::from_millis(1));
        run(&mut meter, &mut now, 10, 0.02, work, false, 50.0);
        let speed = run(&mut meter, &mut now, 1, 0.02, work, false, 59.94);
        assert_eq!(speed.target, 59.94);
    }
}
