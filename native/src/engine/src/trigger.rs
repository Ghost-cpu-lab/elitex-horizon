//! When a held or pressed trigger fires: semi, auto and burst at the gun's rates.
//!
//! The client runs a [`Trigger`] every frame to decide when to shoot; the server checks each shot
//! it is told of with a [`RateGuard`], so a client can't fire faster than the gun allows.

use crate::gun::{FireMode, GunData};

#[derive(Clone, Debug)]
pub struct Trigger {
    /// When the gun may fire next, in seconds.
    next_shot: f64,
    /// Shots left in the burst under way.
    burst_left: u32,
    /// The trigger was down at the last update (for press edges).
    was_down: bool,
    /// The trigger was let go since the last shot (semi needs a fresh press).
    released: bool,
}

impl Default for Trigger {
    fn default() -> Self {
        Trigger { next_shot: f64::NEG_INFINITY, burst_left: 0, was_down: false, released: true }
    }
}

impl Trigger {
    /// Nothing may fire before `time` (drawing the gun, sprinting, a bolt being worked).
    pub fn hold_until(&mut self, time: f64) {
        if time > self.next_shot {
            self.next_shot = time;
        }
    }

    /// Stops a burst under way (out of rounds, a reload).
    pub fn cancel_burst(&mut self) {
        self.burst_left = 0;
    }

    pub fn burst_active(&self) -> bool {
        self.burst_left > 0
    }

    /// The shots due at `now` with the trigger `down`: 0, 1 or, for a frame long enough at a high
    /// rate, more. `can_fire` is asked before each shot (rounds left, not reloading); a refusal ends
    /// the frame and any burst. The trigger keeps its rhythm: a gun at 600 rpm held for a second
    /// fires ten shots whatever the frame rate.
    pub fn update(&mut self, data: &GunData, mode: FireMode, now: f64, down: bool, mut can_fire: impl FnMut() -> bool) -> u32 {
        let pressed = down && !self.was_down;
        self.was_down = down;
        if !down {
            self.released = true;
        }
        let interval = data.shoot_interval();
        let mut shots = 0;
        // Don't let an idle gun bank shots: a trigger pulled late fires from now.
        let catch_up_from = now - interval;
        if self.next_shot < catch_up_from && self.burst_left == 0 {
            self.next_shot = catch_up_from.max(self.next_shot);
        }
        match mode {
            FireMode::Semi => {
                if pressed && self.released && now >= self.next_shot && can_fire() {
                    shots = 1;
                    self.next_shot = now.max(self.next_shot) + interval;
                    self.released = false;
                }
            }
            FireMode::Auto => {
                while down && now >= self.next_shot && shots < 16 {
                    if !can_fire() {
                        break;
                    }
                    shots += 1;
                    self.next_shot = self.next_shot.max(now - interval) + interval;
                }
            }
            FireMode::Burst => {
                let burst_interval = 60.0 / data.burst.bpm;
                if self.burst_left == 0 && now >= self.next_shot && (pressed || (down && data.burst.continuous_shoot)) {
                    self.burst_left = data.burst.count;
                    self.next_shot = self.next_shot.max(now - burst_interval);
                }
                while self.burst_left > 0 && now >= self.next_shot && shots < 16 {
                    if !can_fire() {
                        self.burst_left = 0;
                        break;
                    }
                    shots += 1;
                    self.burst_left -= 1;
                    self.next_shot += burst_interval;
                    if self.burst_left == 0 {
                        // A burst's end waits min_interval (TACZ) and at least the gun's own interval.
                        self.next_shot = self.next_shot - burst_interval + data.burst.min_interval.max(interval);
                    }
                }
            }
        }
        shots
    }
}

/// The server's check on the shots a client claims: a token bucket that fills at the gun's fastest
/// rate. A shot that finds no token is refused.
#[derive(Clone, Debug)]
pub struct RateGuard {
    tokens: f64,
    last: f64,
}

impl Default for RateGuard {
    fn default() -> Self {
        RateGuard { tokens: 1.0, last: f64::NEG_INFINITY }
    }
}

impl RateGuard {
    /// Whether a shot at `now` (server seconds) is within the gun's rate, with room for network
    /// jitter: a few shots may arrive together after a lag spike.
    pub fn allow(&mut self, data: &GunData, now: f64) -> bool {
        let fastest = data.shoot_interval().min(60.0 / data.burst.bpm);
        let capacity = 4.0;
        if self.last.is_finite() {
            self.tokens = (self.tokens + (now - self.last).max(0.0) / (fastest * 0.85)).min(capacity);
        } else {
            self.tokens = capacity;
        }
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;

    fn gun(rpm: f64) -> GunData {
        GunData::from_json(
            &Json::parse(&format!(
                r#"{{"ammo": "x:y", "rpm": {rpm}, "fire_mode": ["auto", "semi", "burst"],
                "burst_data": {{"continuous_shoot": false, "count": 3, "bpm": 900, "min_interval": 0.3}}}}"#
            ))
            .unwrap(),
        )
        .unwrap()
    }

    /// Runs the trigger for `secs` at `fps` and counts the shots.
    fn run(t: &mut Trigger, g: &GunData, mode: FireMode, start: f64, secs: f64, fps: f64, down: bool) -> u32 {
        let mut n = 0;
        let frames = (secs * fps).round() as u32;
        for i in 0..frames {
            n += t.update(g, mode, start + i as f64 / fps, down, || true);
        }
        n
    }

    #[test]
    fn auto_keeps_its_rate_at_any_frame_rate() {
        let g = gun(600.0);
        for fps in [20.0, 60.0, 144.0, 7.0] {
            let mut t = Trigger::default();
            let n = run(&mut t, &g, FireMode::Auto, 0.0, 1.0, fps, true);
            assert!((9..=11).contains(&n), "{fps} fps fired {n}");
        }
    }

    #[test]
    fn semi_needs_a_new_press() {
        let g = gun(600.0);
        let mut t = Trigger::default();
        assert_eq!(run(&mut t, &g, FireMode::Semi, 0.0, 1.0, 60.0, true), 1);
        assert_eq!(t.update(&g, FireMode::Semi, 1.0, false, || true), 0);
        assert_eq!(t.update(&g, FireMode::Semi, 1.01, true, || true), 1);
    }

    #[test]
    fn semi_respects_the_rate_on_spam() {
        let g = gun(60.0); // one a second
        let mut t = Trigger::default();
        assert_eq!(t.update(&g, FireMode::Semi, 0.0, true, || true), 1);
        assert_eq!(t.update(&g, FireMode::Semi, 0.1, false, || true), 0);
        assert_eq!(t.update(&g, FireMode::Semi, 0.2, true, || true), 0);
        assert_eq!(t.update(&g, FireMode::Semi, 0.3, false, || true), 0);
        assert_eq!(t.update(&g, FireMode::Semi, 1.1, true, || true), 1);
    }

    #[test]
    fn burst_fires_its_count_then_waits() {
        let g = gun(600.0);
        let mut t = Trigger::default();
        // One press, held: three shots and no more (continuous_shoot is off).
        assert_eq!(run(&mut t, &g, FireMode::Burst, 0.0, 2.0, 60.0, true), 3);
        // Let go and press again after the burst gap: another three.
        t.update(&g, FireMode::Burst, 2.0, false, || true);
        assert_eq!(run(&mut t, &g, FireMode::Burst, 2.1, 1.0, 60.0, true), 3);
    }

    #[test]
    fn refusal_stops_the_burst() {
        let g = gun(600.0);
        let mut t = Trigger::default();
        let mut left = 1;
        let mut n = 0;
        for i in 0..60 {
            n += t.update(&g, FireMode::Burst, i as f64 / 60.0, true, || {
                if left > 0 {
                    left -= 1;
                    true
                } else {
                    false
                }
            });
        }
        assert_eq!(n, 1);
        assert!(!t.burst_active());
    }

    #[test]
    fn hold_until_delays_the_first_shot() {
        let g = gun(600.0);
        let mut t = Trigger::default();
        t.hold_until(0.5);
        assert_eq!(t.update(&g, FireMode::Auto, 0.2, true, || true), 0);
        assert!(t.update(&g, FireMode::Auto, 0.55, true, || true) >= 1);
    }

    #[test]
    fn guard_refuses_a_flood() {
        let g = gun(600.0); // 0.1 s apart
        let mut guard = RateGuard::default();
        let mut allowed = 0;
        for _ in 0..50 {
            if guard.allow(&g, 10.0) {
                allowed += 1;
            }
        }
        assert!(allowed <= 4, "{allowed}");
        // At the gun's rate every shot passes.
        let mut guard = RateGuard::default();
        assert!((0..100).all(|i| guard.allow(&g, 20.0 + i as f64 * 0.1)));
    }
}
