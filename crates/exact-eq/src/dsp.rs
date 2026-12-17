use std::f64::consts::TAU;
pub fn limit(rate: f64) -> f64 {
    (rate * 0.45).min(20000.).floor()
}
pub fn amplitude(db: f64) -> f64 {
    10f64.powf(db / 20.)
}

// Audio EQ Cookbook, shelves use slope S = 1. Normalize a0 to one.
pub fn coefficients(kind: usize, hz: f64, db: f64, q: f64, rate: f64) -> [f64; 5] {
    let (s, c) = (TAU * hz.clamp(20., limit(rate)) / rate).sin_cos();
    let alpha = s / (2. * q.clamp(0.1, 10.));
    let a = amplitude(db.clamp(-18., 18.) / 2.);
    let p = a + 1.;
    let m = a - 1.;
    let t = (2. * a).sqrt() * s;
    let [b0, b1, b2, a0, a1, a2] = match kind {
        1 => [
            (1. - c) / 2.,
            1. - c,
            (1. - c) / 2.,
            1. + alpha,
            -2. * c,
            1. - alpha,
        ],
        2 => [
            (1. + c) / 2.,
            -1. - c,
            (1. + c) / 2.,
            1. + alpha,
            -2. * c,
            1. - alpha,
        ],
        3 => [
            a * (p - m * c + t),
            2. * a * (m - p * c),
            a * (p - m * c - t),
            p + m * c + t,
            -2. * (m + p * c),
            p + m * c - t,
        ],
        4 => [
            a * (p + m * c + t),
            -2. * a * (m + p * c),
            a * (p + m * c - t),
            p - m * c + t,
            2. * (m - p * c),
            p - m * c - t,
        ],
        _ => [
            1. + alpha * a,
            -2. * c,
            1. - alpha * a,
            1. + alpha / a,
            -2. * c,
            1. - alpha / a,
        ],
    };
    [b0, b1, b2, a1, a2].map(|x| x / a0)
}
#[derive(Default)]
pub struct Filter {
    history: [f64; 4],
    coeff: [f64; 5],
}
impl Filter {
    pub fn process(&mut self, x: f64, target: [f64; 5], speed: f64, dry: f64, gain: f64) -> f64 {
        if !x.is_finite() {
            self.history = [0.; 4];
            return 0.;
        }
        for (v, end) in self.coeff.iter_mut().zip(target) {
            *v += speed * (end - *v)
        }
        let [b0, b1, b2, a1, a2] = self.coeff;
        let [x1, x2, y1, y2] = self.history;
        let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        if !y.is_finite() {
            *self = Self::default();
            return 0.;
        }
        self.history = [x, x1, y, y1];
        ((y + (x - y) * dry) * gain).clamp(-0.8, 0.8)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stability() {
        for rate in [32000., 44100., 48000., 96000., 192000.] {
            assert!(limit(rate) < rate / 2.);
            for kind in 0..5 {
                for freq in [20., rate] {
                    for db in [-18., 18.] {
                        for q in [0.1, 10.] {
                            let c = coefficients(kind, freq, db, q, rate);
                            assert!(c[4].abs() < 1. && c[3].abs() < 1. + c[4]);
                            let mut f = Filter::default();
                            for i in 0..4096 {
                                f.process(if i == 0 { 1. } else { 0. }, c, 1., 0., 1.);
                                assert!(f.history[2].abs() < 20.)
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn response() {
        let mut f = Filter::default();
        for (kind, x) in [(1, -1_f64), (2, 1.)] {
            let c = coefficients(kind, 1000., 0., 0.707, 48000.);
            for i in 0..2000 {
                let y = f.process(0.25 * x.powi(i), c, 1., 0., 1.);
                if i > 1500 {
                    assert!(y.abs() < 1e-8)
                }
            }
            assert!((f.process(0.5, c, 1., 1., amplitude(-20.)) - 0.05).abs() < 1e-10);
        }
        let c = coefficients(0, 1000., 0., 1., 44100.);
        assert_eq!(f.process(f64::NAN, c, 1., 0., 1.), 0.);
        assert_eq!(f.process(0.4, c, 1., 0., 1.), 0.4)
    }
}
