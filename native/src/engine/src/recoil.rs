//! Camera recoil as TACZ plays it: each shot draws a value for every key frame, a natural cubic
//! spline runs through `(0 ms, 0)` and `(time * 1000 + 30 ms, value)`, and the camera follows the
//! spline's change from frame to frame. Pitch values turn the view up, yaw values to the right.

use crate::gun::{GunData, RecoilKey};
use crate::math::{Rng, Spline};

fn spline(keys: &[RecoilKey], modifier: f64, rng: &mut Rng) -> Spline {
    let mut points = Vec::with_capacity(keys.len() + 1);
    points.push((0.0, 0.0));
    for k in keys {
        points.push((k.time * 1000.0 + 30.0, rng.range(k.min, k.max) * modifier));
    }
    Spline::new(&points)
}

/// One shot's recoil as it plays out.
#[derive(Clone, Debug)]
struct Kick {
    start_ms: f64,
    pitch: Spline,
    yaw: Spline,
    last_pitch: f64,
    last_yaw: f64,
}

/// The recoil under way: overlapping kicks from a burst of shots add up.
#[derive(Clone, Debug, Default)]
pub struct Recoil {
    kicks: Vec<Kick>,
}

impl Recoil {
    /// A shot at `now_ms`. `pitch_mod` and `yaw_mod` scale it (aiming, attachments, crawling).
    pub fn shoot(&mut self, data: &GunData, now_ms: f64, pitch_mod: f64, yaw_mod: f64, rng: &mut Rng) {
        let pitch = spline(&data.recoil_pitch, pitch_mod, rng);
        let yaw = spline(&data.recoil_yaw, yaw_mod, rng);
        self.kicks.push(Kick { start_ms: now_ms, pitch, yaw, last_pitch: 0.0, last_yaw: 0.0 });
    }

    /// How far to turn the view since the last call, in degrees: `(up, right)`.
    pub fn step(&mut self, now_ms: f64) -> (f64, f64) {
        let mut up = 0.0;
        let mut right = 0.0;
        self.kicks.retain_mut(|k| {
            let t = now_ms - k.start_ms;
            let p = k.pitch.value(t);
            let y = k.yaw.value(t);
            up += p - k.last_pitch;
            right += y - k.last_yaw;
            k.last_pitch = p;
            k.last_yaw = y;
            t < k.pitch.end().max(k.yaw.end())
        });
        (up, right)
    }

    pub fn active(&self) -> bool {
        !self.kicks.is_empty()
    }

    pub fn clear(&mut self) {
        self.kicks.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;

    fn ak() -> GunData {
        GunData::from_json(
            &Json::parse(
                r#"{"ammo": "x:y", "recoil": {
                "pitch": [ {"time": 0, "value": [0.72, 0.82]}, {"time": 0.15, "value": [0.72, 0.82]},
                           {"time": 0.42, "value": [-0.28, -0.24]}, {"time": 0.65, "value": [0, 0]} ],
                "yaw": [ {"time": 0, "value": [-0.28, 0.28]}, {"time": 0.15, "value": [-0.28, 0.28]}, {"time": 0.42, "value": [0, 0]} ] } }"#,
            )
            .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn a_kick_goes_up_then_comes_back() {
        let g = ak();
        let mut r = Recoil::default();
        let mut rng = Rng::new(1);
        r.shoot(&g, 1000.0, 1.0, 1.0, &mut rng);
        let mut total_up = 0.0;
        let mut peak: f64 = 0.0;
        let mut t = 1000.0;
        while t < 2000.0 {
            t += 1000.0 / 144.0;
            total_up += r.step(t).0;
            peak = peak.max(total_up);
        }
        // A natural cubic spline swings past its knots between them, as TACZ's does: the steep
        // 0 -> 30 ms rise carries the view above the 0.72..0.82 key frames before it settles back.
        assert!((0.72..2.0).contains(&peak), "peak {peak}");
        // The last key frame is 0: the view ends where it started.
        assert!(total_up.abs() < 1e-9, "{total_up}");
        assert!(!r.active());
    }

    #[test]
    fn the_same_at_any_frame_rate() {
        let g = ak();
        let at = |fps: f64| {
            let mut r = Recoil::default();
            r.shoot(&g, 0.0, 1.0, 1.0, &mut Rng::new(3));
            let mut up = 0.0;
            let mut t = 0.0;
            while t < 200.0 {
                t = (t + 1000.0 / fps).min(200.0);
                up += r.step(t).0;
            }
            up
        };
        assert!((at(30.0) - at(240.0)).abs() < 1e-9);
    }

    #[test]
    fn modifier_scales_the_kick() {
        let g = ak();
        let mut a = Recoil::default();
        let mut b = Recoil::default();
        a.shoot(&g, 0.0, 1.0, 1.0, &mut Rng::new(9));
        b.shoot(&g, 0.0, 0.5, 1.0, &mut Rng::new(9));
        let (ua, _) = a.step(100.0);
        let (ub, _) = b.step(100.0);
        assert!((ua * 0.5 - ub).abs() < 1e-9);
    }
}
