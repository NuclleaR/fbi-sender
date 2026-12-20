//! Smoothed transfer speed for the progress line.

use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_millis(500);
const SMOOTHING: f64 = 0.3;

#[derive(Default)]
pub struct Rate {
    last: Option<(Instant, u64)>,
    speed: Option<f64>,
}

impl Rate {
    /// Feed the total bytes sent so far. Samples closer than 0.5 s are ignored.
    pub fn update(&mut self, now: Instant, total: u64) {
        let Some((t0, b0)) = self.last else {
            self.last = Some((now, total));
            return;
        };
        let dt = now.duration_since(t0);
        if dt < WINDOW {
            return;
        }
        let inst = total.saturating_sub(b0) as f64 / dt.as_secs_f64();
        self.speed = Some(match self.speed {
            Some(s) => (1.0 - SMOOTHING) * s + SMOOTHING * inst,
            None => inst,
        });
        self.last = Some((now, total));
    }

    pub fn bytes_per_sec(&self) -> Option<f64> {
        self.speed
    }

    pub fn eta(&self, remaining: u64) -> Option<Duration> {
        let s = self.speed.filter(|&s| s > 0.0)?;
        Some(Duration::from_secs_f64(remaining as f64 / s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_speed_until_two_samples() {
        let mut r = Rate::default();
        let t = Instant::now();
        r.update(t, 0);
        assert_eq!(r.bytes_per_sec(), None);
        r.update(t + Duration::from_secs(1), 1000);
        assert_eq!(r.bytes_per_sec(), Some(1000.0));
    }

    #[test]
    fn ignores_samples_inside_window() {
        let mut r = Rate::default();
        let t = Instant::now();
        r.update(t, 0);
        r.update(t + Duration::from_millis(100), 5000);
        assert_eq!(r.bytes_per_sec(), None);
    }

    #[test]
    fn smooths_changes() {
        let mut r = Rate::default();
        let t = Instant::now();
        r.update(t, 0);
        r.update(t + Duration::from_secs(1), 1000);
        r.update(t + Duration::from_secs(2), 3000);
        // 0.7 * 1000 + 0.3 * 2000
        assert!((r.bytes_per_sec().unwrap() - 1300.0).abs() < 1e-9);
    }

    #[test]
    fn eta_from_speed() {
        let mut r = Rate::default();
        let t = Instant::now();
        r.update(t, 0);
        r.update(t + Duration::from_secs(1), 1000);
        assert_eq!(r.eta(5000), Some(Duration::from_secs(5)));
        assert_eq!(Rate::default().eta(5000), None);
    }
}
