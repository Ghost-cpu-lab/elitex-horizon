//! Small maths: a seedable random source, a natural cubic spline and 3-vectors.

/// SplitMix64: small, fast, good enough for spread and recoil draws.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    pub fn range(&mut self, min: f64, max: f64) -> f64 {
        min + self.next_f64() * (max - min)
    }

    /// Vanilla's `RandomSource.triangle(mode, deviation)`: `mode + deviation * (u1 - u2)`.
    pub fn triangle(&mut self, mode: f64, deviation: f64) -> f64 {
        mode + deviation * (self.next_f64() - self.next_f64())
    }
}

/// A natural cubic spline through points with increasing x (Apache Commons' `SplineInterpolator`,
/// which TACZ's recoil uses). Outside the points it holds the end values.
#[derive(Clone, Debug, PartialEq)]
pub struct Spline {
    x: Vec<f64>,
    y: Vec<f64>,
    /// Second derivatives at the knots.
    m: Vec<f64>,
}

impl Spline {
    /// Points must have strictly increasing x; equal or decreasing x are dropped.
    pub fn new(points: &[(f64, f64)]) -> Spline {
        let mut x: Vec<f64> = Vec::with_capacity(points.len());
        let mut y: Vec<f64> = Vec::with_capacity(points.len());
        for &(px, py) in points {
            if x.last().is_none_or(|&last| px > last) {
                x.push(px);
                y.push(py);
            }
        }
        let n = x.len();
        let mut m = vec![0.0; n];
        if n >= 3 {
            // Tridiagonal solve for the interior second derivatives (natural ends: m0 = mn = 0).
            let mut c_prime = vec![0.0; n];
            let mut d_prime = vec![0.0; n];
            for i in 1..n - 1 {
                let h0 = x[i] - x[i - 1];
                let h1 = x[i + 1] - x[i];
                let a = h0;
                let b = 2.0 * (h0 + h1);
                let c = h1;
                let d = 6.0 * ((y[i + 1] - y[i]) / h1 - (y[i] - y[i - 1]) / h0);
                let denom = b - a * c_prime[i - 1];
                c_prime[i] = c / denom;
                d_prime[i] = (d - a * d_prime[i - 1]) / denom;
            }
            for i in (1..n - 1).rev() {
                m[i] = d_prime[i] - c_prime[i] * m[i + 1];
            }
        }
        Spline { x, y, m }
    }

    pub fn end(&self) -> f64 {
        self.x.last().copied().unwrap_or(0.0)
    }

    pub fn value(&self, t: f64) -> f64 {
        let n = self.x.len();
        match n {
            0 => return 0.0,
            1 => return self.y[0],
            _ => {}
        }
        if t <= self.x[0] {
            return self.y[0];
        }
        if t >= self.x[n - 1] {
            return self.y[n - 1];
        }
        let i = match self.x.binary_search_by(|v| v.total_cmp(&t)) {
            Ok(i) => return self.y[i],
            Err(i) => i - 1,
        };
        let h = self.x[i + 1] - self.x[i];
        let a = (self.x[i + 1] - t) / h;
        let b = (t - self.x[i]) / h;
        a * self.y[i] + b * self.y[i + 1] + ((a * a * a - a) * self.m[i] + (b * b * b - b) * self.m[i + 1]) * h * h / 6.0
    }
}

pub type V3 = [f64; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}

pub fn normalize(a: V3) -> V3 {
    let l = length(a);
    if l < 1e-12 { [0.0, 0.0, 0.0] } else { scale(a, 1.0 / l) }
}

pub fn distance(a: V3, b: V3) -> f64 {
    length(sub(a, b))
}

/// Vanilla's view vector for `pitch` (x rotation, down positive) and `yaw` (y rotation), in degrees.
pub fn view_vector(pitch: f64, yaw: f64) -> V3 {
    let p = pitch.to_radians();
    let y = -yaw.to_radians();
    let cp = p.cos();
    [y.sin() * cp, -p.sin(), y.cos() * cp]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spline_passes_through_points_and_is_smooth() {
        let s = Spline::new(&[(0.0, 0.0), (30.0, 0.8), (180.0, 0.8), (450.0, -0.3), (680.0, 0.0)]);
        for (x, y) in [(0.0, 0.0), (30.0, 0.8), (180.0, 0.8), (450.0, -0.3), (680.0, 0.0)] {
            assert!((s.value(x) - y).abs() < 1e-9, "{x}");
        }
        // Between knots it stays continuous.
        let e = 1e-6;
        assert!((s.value(100.0 - e) - s.value(100.0 + e)).abs() < 1e-5);
        assert_eq!(s.value(5000.0), 0.0);
        assert_eq!(s.end(), 680.0);
    }

    #[test]
    fn spline_of_two_points_is_a_line() {
        let s = Spline::new(&[(0.0, 0.0), (10.0, 5.0)]);
        assert!((s.value(4.0) - 2.0).abs() < 1e-12);
    }

    #[test]
    fn triangle_stays_in_range() {
        let mut r = Rng::new(7);
        for _ in 0..10_000 {
            let v = r.triangle(0.0, 2.0);
            assert!((-2.0..=2.0).contains(&v));
        }
    }

    #[test]
    fn view_vector_matches_vanilla() {
        // Yaw 0 looks south (+z); pitch 90 looks down.
        let v = view_vector(0.0, 0.0);
        assert!((v[2] - 1.0).abs() < 1e-12);
        let d = view_vector(90.0, 0.0);
        assert!((d[1] + 1.0).abs() < 1e-12);
        // Yaw 90 looks west (-x).
        let w = view_vector(0.0, 90.0);
        assert!((w[0] + 1.0).abs() < 1e-12);
    }
}
