//! Rotations and rigid transforms for the gun model, with TACZ's conventions: Euler angles turn
//! about Z, then Y, then X (as a Minecraft `ModelPart` does), matrices are applied to column vectors
//! and `translate`/`rotate` multiply on the right, as JOML's do.

pub type Quat = [f32; 4];
pub type V3f = [f32; 3];

pub const QUAT_ID: Quat = [0.0, 0.0, 0.0, 1.0];

pub fn q_mul(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

pub fn q_axis_angle(axis: V3f, radians: f32) -> Quat {
    let (s, c) = (radians * 0.5).sin_cos();
    [axis[0] * s, axis[1] * s, axis[2] * s, c]
}

pub fn q_normalize(q: Quat) -> Quat {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n < 1e-12 {
        return QUAT_ID;
    }
    [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
}

/// TACZ's `MathUtil.toQuaternion(pitch, yaw, roll)`: Z, then Y, then X, in radians.
pub fn q_euler(x: f32, y: f32, z: f32) -> Quat {
    let (sy, cy) = ((z * 0.5) as f64).sin_cos();
    let (sp, cp) = ((y * 0.5) as f64).sin_cos();
    let (sr, cr) = ((x * 0.5) as f64).sin_cos();
    [
        (cy * cp * sr - sy * sp * cr) as f32,
        (sy * cp * sr + cy * sp * cr) as f32,
        (sy * cp * cr - cy * sp * sr) as f32,
        (cy * cp * cr + sy * sp * sr) as f32,
    ]
}

/// TACZ's `MathUtil.toEulerAngles`: the inverse of [`q_euler`].
pub fn q_to_euler(q: Quat) -> V3f {
    let [x, y, z, w] = q.map(|v| v as f64);
    let sinr = 2.0 * (w * x + y * z);
    let cosr = 1.0 - 2.0 * (x * x + y * y);
    let sinp = 2.0 * (w * y - z * x);
    let pitch = if sinp.abs() >= 1.0 { std::f64::consts::FRAC_PI_2.copysign(sinp) } else { sinp.asin() };
    let siny = 2.0 * (w * z + y * x);
    let cosy = 1.0 - 2.0 * (y * y + z * z);
    [sinr.atan2(cosr) as f32, pitch as f32, siny.atan2(cosy) as f32]
}

/// TACZ's `MathUtil.slerp`: the shorter way round.
pub fn q_slerp(a: Quat, b: Quat, t: f32) -> Quat {
    let mut b = b;
    let mut dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if dot < 0.0 {
        b = b.map(|v| -v);
        dot = -dot;
    }
    let (s0, s1) = if 1.0 - dot > 1e-6 {
        let omega = dot.min(1.0).acos();
        let inv = 1.0 / omega.sin();
        (((1.0 - t) * omega).sin() * inv, (t * omega).sin() * inv)
    } else {
        (1.0 - t, t)
    };
    [s0 * a[0] + s1 * b[0], s0 * a[1] + s1 * b[1], s0 * a[2] + s1 * b[2], s0 * a[3] + s1 * b[3]]
}

pub fn q_conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

/// The axis and the angle in degrees, for a draw call that turns about an axis.
pub fn q_axis_degrees(q: Quat) -> Option<(V3f, f32)> {
    let q = q_normalize(q);
    let s = (1.0 - q[3] * q[3]).max(0.0).sqrt();
    if s < 1e-6 {
        return None;
    }
    let angle = 2.0 * q[3].clamp(-1.0, 1.0).acos();
    Some(([q[0] / s, q[1] / s, q[2] / s], angle.to_degrees()))
}

/// TACZ's `MathUtil.blendQuaternion`: adds rotations as their logarithms.
pub fn q_blend(to: Quat, from: Quat) -> Quat {
    let a = q_log(q_normalize(to));
    let b = q_log(q_normalize(from));
    q_normalize(q_exp([a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]))
}

fn q_log(q: Quat) -> Quat {
    let v = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt();
    if v < 1e-9 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    let theta = v.atan2(q[3]);
    [q[0] / v * theta, q[1] / v * theta, q[2] / v * theta, 0.0]
}

fn q_exp(q: Quat) -> Quat {
    let theta = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt();
    if theta < 1e-9 {
        return QUAT_ID;
    }
    let s = theta.sin() / theta;
    [q[0] * s, q[1] * s, q[2] * s, theta.cos()]
}

/// TACZ's `MathUtil.multiplyQuaternion`: the same turn, `k` times as far.
pub fn q_scale_angle(q: Quat, k: f32) -> Quat {
    match q_axis_degrees(q) {
        Some((axis, deg)) => q_axis_angle(axis, deg.to_radians() * k),
        None => QUAT_ID,
    }
}

/// A 4x4 matrix, column-major: `m[col][row]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4 {
    pub m: [[f32; 4]; 4],
}

impl Default for Mat4 {
    fn default() -> Self {
        Mat4::IDENTITY
    }
}

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] };

    pub fn mul(&self, o: &Mat4) -> Mat4 {
        let mut r = [[0.0f32; 4]; 4];
        for (c, col) in r.iter_mut().enumerate() {
            for (row, cell) in col.iter_mut().enumerate() {
                *cell = (0..4).map(|k| self.m[k][row] * o.m[c][k]).sum();
            }
        }
        Mat4 { m: r }
    }

    pub fn from_quat(q: Quat) -> Mat4 {
        let [x, y, z, w] = q;
        let (xx, yy, zz) = (x * x, y * y, z * z);
        let (xy, xz, yz, wx, wy, wz) = (x * y, x * z, y * z, w * x, w * y, w * z);
        Mat4 {
            m: [
                [1.0 - 2.0 * (yy + zz), 2.0 * (xy + wz), 2.0 * (xz - wy), 0.0],
                [2.0 * (xy - wz), 1.0 - 2.0 * (xx + zz), 2.0 * (yz + wx), 0.0],
                [2.0 * (xz + wy), 2.0 * (yz - wx), 1.0 - 2.0 * (xx + yy), 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn translate(&mut self, v: V3f) {
        let t = Mat4 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [v[0], v[1], v[2], 1.0]] };
        *self = self.mul(&t);
    }

    pub fn rotate(&mut self, q: Quat) {
        *self = self.mul(&Mat4::from_quat(q));
    }

    pub fn translation(&self) -> V3f {
        [self.m[3][0], self.m[3][1], self.m[3][2]]
    }

    pub fn set_translation(&mut self, v: V3f) {
        self.m[3][0] = v[0];
        self.m[3][1] = v[1];
        self.m[3][2] = v[2];
    }

    pub fn point(&self, p: V3f) -> V3f {
        let mut r = [0.0; 3];
        for (i, out) in r.iter_mut().enumerate() {
            *out = self.m[0][i] * p[0] + self.m[1][i] * p[1] + self.m[2][i] * p[2] + self.m[3][i];
        }
        r
    }

    pub fn direction(&self, p: V3f) -> V3f {
        let mut r = [0.0; 3];
        for (i, out) in r.iter_mut().enumerate() {
            *out = self.m[0][i] * p[0] + self.m[1][i] * p[1] + self.m[2][i] * p[2];
        }
        r
    }

    /// The rotation of a rigid matrix as a quaternion.
    pub fn rotation(&self) -> Quat {
        let m = &self.m;
        let (m00, m11, m22) = (m[0][0], m[1][1], m[2][2]);
        let trace = m00 + m11 + m22;
        let q = if trace > 0.0 {
            let s = (trace + 1.0).sqrt() * 2.0;
            [(m[1][2] - m[2][1]) / s, (m[2][0] - m[0][2]) / s, (m[0][1] - m[1][0]) / s, 0.25 * s]
        } else if m00 > m11 && m00 > m22 {
            let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
            [0.25 * s, (m[1][0] + m[0][1]) / s, (m[2][0] + m[0][2]) / s, (m[1][2] - m[2][1]) / s]
        } else if m11 > m22 {
            let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
            [(m[1][0] + m[0][1]) / s, 0.25 * s, (m[2][1] + m[1][2]) / s, (m[2][0] - m[0][2]) / s]
        } else {
            let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
            [(m[2][0] + m[0][2]) / s, (m[2][1] + m[1][2]) / s, 0.25 * s, (m[0][1] - m[1][0]) / s]
        };
        q_normalize(q)
    }
}

/// TACZ's `MathUtil.applyMatrixLerp(from, to, result, alpha)` on rigid matrices: `result` moves by
/// `alpha` of the way from `from`'s translation to `to`'s, and turns by `alpha` of the turn from
/// `from`'s rotation to `to`'s.
pub fn lerp_rigid(result: &mut Mat4, from: &Mat4, to: &Mat4, alpha: f32) {
    let (a, b) = (from.translation(), to.translation());
    let t = result.translation();
    result.set_translation([t[0] + (b[0] - a[0]) * alpha, t[1] + (b[1] - a[1]) * alpha, t[2] + (b[2] - a[2]) * alpha]);
    let relative = q_mul(q_conj(from.rotation()), to.rotation());
    result.rotate(q_slerp(QUAT_ID, relative, alpha));
}

/// Second-order spring dynamics (used for smooth ADS & jump weapon sway).
/// Integrated continuously with fine sub-stepping so transitions stay silky-smooth at any FPS.
#[derive(Clone, Debug)]
pub struct Dynamics {
    k1: f32,
    k2: f32,
    k3: f32,
    py: f32,
    pyd: f32,
    px: f32,
    target: f32,
    clock: f64,
}

impl Dynamics {
    pub fn new(f: f32, z: f32, r: f32, x0: f32) -> Dynamics {
        let pi = std::f32::consts::PI;
        Dynamics { k1: z / (pi * f), k2: 1.0 / ((2.0 * pi * f) * (2.0 * pi * f)), k3: r * z / (2.0 * pi * f), py: x0, pyd: 0.0, px: x0, target: x0, clock: 0.0 }
    }

    /// Advances continuously to `now` (seconds) toward `target` and returns the smoothed value.
    pub fn update(&mut self, target: f32, now: f64) -> f32 {
        self.target = target;
        if self.clock == 0.0 || now < self.clock || now - self.clock > 1.0 {
            self.clock = now;
            self.px = target;
            return self.py;
        }
        let total_dt = (now - self.clock) as f32;
        if total_dt <= 1e-6 {
            return self.py;
        }
        self.clock = now;
        // Sub-step at <= 1/240 s so integration is unconditionally stable and completely free
        // of 20 Hz staircase stutter at 60 / 120 / 144 / 240+ FPS.
        let steps = ((total_dt * 240.0).ceil() as usize).clamp(1, 64);
        let t = total_dt / (steps as f32);
        let k2_stable = self.k2.max(t * t * 0.5 + t * self.k1 * 0.5).max(t * self.k1);
        let x0 = self.px;
        let dx = target - x0;
        let xd = dx / total_dt;
        for i in 1..=steps {
            let x = x0 + dx * (i as f32 / steps as f32);
            self.py += t * self.pyd;
            self.pyd += t * (x + self.k3 * xd - self.py - self.k1 * self.pyd) / k2_stable;
        }
        self.px = target;
        if !self.py.is_finite() || !self.pyd.is_finite() {
            self.py = target;
            self.pyd = 0.0;
        }
        self.py
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn euler_round_trips() {
        let e = [0.3, -0.5, 1.1];
        let back = q_to_euler(q_euler(e[0], e[1], e[2]));
        assert!(e.iter().zip(back).all(|(a, b)| close(*a, b)), "{back:?}");
    }

    #[test]
    fn euler_is_z_then_y_then_x() {
        let q = q_euler(0.4, 0.7, -0.2);
        let r = q_mul(q_mul(q_axis_angle([0.0, 0.0, 1.0], -0.2), q_axis_angle([0.0, 1.0, 0.0], 0.7)), q_axis_angle([1.0, 0.0, 0.0], 0.4));
        assert!(q.iter().zip(r).all(|(a, b)| close(*a, b)), "{q:?} {r:?}");
    }

    #[test]
    fn matrix_rotation_round_trips() {
        let q = q_normalize(q_euler(0.2, 2.5, -1.3));
        let back = Mat4::from_quat(q).rotation();
        let same = q.iter().zip(back).all(|(a, b)| close(*a, b)) || q.iter().zip(back).all(|(a, b)| close(*a, -b));
        assert!(same, "{q:?} {back:?}");
    }

    #[test]
    fn rigid_lerp_reaches_the_target() {
        let mut from = Mat4::IDENTITY;
        from.translate([1.0, 2.0, 3.0]);
        let mut to = Mat4::IDENTITY;
        to.translate([-1.0, 0.0, 5.0]);
        to.rotate(q_euler(0.0, 1.0, 0.0));
        let mut r = from;
        lerp_rigid(&mut r, &from, &to, 1.0);
        let p = r.point([0.3, 0.2, 0.1]);
        let q = to.point([0.3, 0.2, 0.1]);
        assert!(p.iter().zip(q).all(|(a, b)| close(*a, b)), "{p:?} {q:?}");
    }

    #[test]
    fn dynamics_settle_on_the_target() {
        let mut d = Dynamics::new(1.2, 1.2, 0.5, 0.0);
        let mut v = 0.0;
        for i in 1..=100 {
            v = d.update(1.0, 1.0 + i as f64 * 0.05);
        }
        assert!(close(v, 1.0), "{v}");
    }

    #[test]
    fn dynamics_is_smooth_at_high_fps() {
        let mut d = Dynamics::new(1.8, 1.05, 0.4, 0.0);
        let mut prev = d.update(0.0, 1.0);
        for i in 1..=24 {
            let t = 1.0 + i as f64 / 120.0;
            let target = (i as f32 / 24.0).min(1.0);
            let cur = d.update(target, t);
            assert!(cur > prev, "frame {i} stalled: prev={prev} cur={cur}");
            prev = cur;
        }
    }
}
