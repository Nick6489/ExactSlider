/// How slider positions map to values. Keyboard increments stay additive in both modes.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Mapping {
    /// Equal distances represent equal differences in value.
    #[default]
    Linear,
    /// Equal distances represent equal ratios. The minimum must be positive.
    Logarithmic,
}

/// A slider operation that can fail with a static validation or setup message.
pub type Result<T = ()> = std::result::Result<T, &'static str>;

#[derive(Clone)]
pub(crate) struct Model {
    pub min: f64,
    pub max: f64,
    pub resolution: f64,
    pub step: f64,
    pub page: f64,
    pub value: f64,
    pub reset: f64,
    detent: Option<f64>,
    pub mapping: Mapping,
    pub precision: usize,
    pub unit: String,
    pub editing: bool,
    pub ticks: i32,
    mapped_max: f64,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            min: 0.,
            max: 100.,
            resolution: 1.,
            step: 1.,
            page: 10.,
            value: 0.,
            reset: 0.,
            detent: None,
            mapping: Mapping::Linear,
            precision: 0,
            unit: String::new(),
            editing: false,
            ticks: 100,
            mapped_max: 100.,
        }
    }
}
impl Model {
    pub fn configure(&mut self) -> Result {
        let span = self.max - self.min;
        if !span.is_finite()
            || span <= 0.
            || self.precision > 15
            || self.unit.contains('\0')
            || [self.resolution, self.step, self.page]
                .iter()
                .any(|x| !x.is_finite() || *x <= 0.)
        {
            return Err("Invalid range, unit, precision or increment");
        }
        // Reserve a full final position interval even for a partial grid cell.
        let count = span / self.resolution;
        let whole = count.round();
        self.mapped_max = if count <= 1. || (count - whole).abs() <= 8. * f64::EPSILON * count {
            self.max
        } else {
            count.ceil().mul_add(self.resolution, self.min)
        };
        let span = self.mapped_max - self.min;
        let ticks = match self.mapping {
            Mapping::Linear => span / self.resolution,
            Mapping::Logarithmic if self.min > 0. => {
                (self.mapped_max / self.resolution) * (span / self.min).ln_1p()
            }
            _ => return Err("Logarithmic ranges must be positive"),
        };
        if !ticks.is_finite()
            || ticks.ceil() > i32::MAX as f64
            || self.resolution <= self.min.abs().max(self.max.abs()) * f64::EPSILON * 4.
        {
            return Err("Resolution exceeds slider capacity");
        }
        self.ticks = (ticks.ceil() as i32).max(1);
        self.value = self.snap(self.value.clamp(self.min, self.max));
        self.reset = self.snap(self.reset.clamp(self.min, self.max));
        Ok(())
    }
    fn snap(&self, v: f64) -> f64 {
        if v >= self.max {
            return v + 0.;
        }
        let n = (v - self.min) / self.resolution;
        let grid = (n + 4. * f64::EPSILON * n)
            .round()
            .mul_add(self.resolution, self.min)
            .clamp(self.min, self.max);
        if self.max - v < (grid - v).abs() {
            return self.max + 0.;
        }
        // Remove binary cancellation noise on ordinary decimal grids.
        for p in 0..=12 {
            let scale = 10_f64.powi(p);
            let a = self.min * scale;
            let b = self.resolution * scale;
            if a.fract() == 0. && b.fract() == 0. && grid.abs() * scale < 4.5e15 {
                return (grid * scale).round() / scale + 0.;
            }
        }
        grid + 0.
    }
    pub fn update(&mut self, v: f64, notify: bool) -> Result<bool> {
        if !(self.min..=self.max).contains(&v) {
            return Err("Enter a number within the slider range");
        }
        let next = self.snap(v);
        let changed = next != self.value;
        self.value = next;
        Ok(changed && notify)
    }
    pub fn set_detent(&mut self, target: Option<f64>) -> Result {
        if target.is_some_and(|v| !(self.min..=self.max).contains(&v)) {
            return Err("Detent must be within the slider range");
        }
        self.detent = target;
        Ok(())
    }
    pub fn detent(&self) -> Option<f64> {
        // Preserve the requested target across temporary range and resolution changes.
        self.detent
            .filter(|v| (self.min..=self.max).contains(v))
            .map(|v| self.snap(v))
    }
    pub fn adjust(&mut self, delta: f64) -> bool {
        self.update((self.value + delta).clamp(self.min, self.max), true)
            .unwrap()
    }
    pub fn position(&self) -> i32 {
        if self.value == self.max {
            return self.ticks;
        }
        let f = match self.mapping {
            Mapping::Linear => (self.value - self.min) / (self.mapped_max - self.min),
            Mapping::Logarithmic => {
                ((self.value - self.min) / self.min).ln_1p()
                    / ((self.mapped_max - self.min) / self.min).ln_1p()
            }
        };
        (f * self.ticks as f64).round() as i32
    }
    pub fn at(&self, pos: i32) -> f64 {
        if pos <= 0 {
            return self.min;
        }
        if pos >= self.ticks {
            return self.max;
        }
        let f = pos as f64 / self.ticks as f64;
        let raw = match self.mapping {
            Mapping::Linear => f.mul_add(self.mapped_max - self.min, self.min),
            Mapping::Logarithmic => {
                self.min * (f * ((self.mapped_max - self.min) / self.min).ln_1p()).exp()
            }
        };
        if self.mapped_max > self.max {
            let index = ((raw - self.min) / self.resolution).round();
            self.snap(index.mul_add(self.resolution, self.min))
        } else {
            self.snap(raw)
        }
    }
    pub fn display(&self) -> String {
        format!("{:.*} {}", self.precision, self.value, self.unit)
            .trim_end()
            .into()
    }
    /// Texts at least as wide as that of every value in the range. All digits are zeros because
    /// digits may differ in width.
    pub fn widest_displays(&self) -> [String; 2] {
        [self.min, self.max].map(|value| {
            let end = Self {
                value,
                ..self.clone()
            };
            end.display().replace(|c: char| c.is_ascii_digit(), "0")
        })
    }
    pub fn begin(&mut self) -> Option<String> {
        if std::mem::replace(&mut self.editing, true) {
            return None;
        }
        let s = format!("{:.*}", self.precision, self.value);
        Some(if s.parse() == Ok(self.value) {
            s
        } else {
            self.value.to_string()
        })
    }
    pub fn finish(&mut self, text: Option<&str>) -> Result<bool> {
        if !std::mem::take(&mut self.editing) {
            return Ok(false);
        }
        let Some(s) = text.map(str::trim) else {
            return Ok(false);
        };
        let s = s.strip_suffix(&self.unit).unwrap_or(s).trim_end();
        let err = "Enter a signed decimal using a period";
        if !s.bytes().all(|b| b.is_ascii_digit() || b"+-.".contains(&b)) {
            return Err(err);
        }
        self.update(s.parse().map_err(|_| err)?, true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detent_is_optional_and_independent_of_reset_and_steps() {
        let mut m = Model {
            min: -18.,
            max: 18.,
            resolution: 0.001,
            step: 0.5,
            value: -4.25,
            reset: -6.,
            ..Model::default()
        };
        m.configure().unwrap();
        assert_eq!(m.detent(), None);
        m.set_detent(Some(0.)).unwrap();
        assert_eq!(m.value, -4.25);
        assert!(m.update(m.detent().unwrap(), true).unwrap());
        assert!(!m.update(m.detent().unwrap(), true).unwrap());
        assert_eq!(m.value, 0.);
        assert_eq!(m.reset, -6.);
        m.set_detent(Some(3.125)).unwrap();
        for invalid in [f64::NAN, f64::INFINITY, -19., 19.] {
            assert!(m.set_detent(Some(invalid)).is_err());
        }
        assert_eq!(m.detent(), Some(3.125));
        m.max = 3.;
        m.configure().unwrap();
        assert_eq!(m.detent(), None);
        m.max = 18.;
        m.resolution = 0.1;
        m.configure().unwrap();
        assert_eq!(m.detent(), Some(3.1));
        m.set_detent(None).unwrap();
        assert_eq!(m.detent(), None);
    }
    #[test]
    fn mappings() {
        for mut m in [
            Model {
                min: -18.,
                max: 18.,
                resolution: 0.001,
                ..Model::default()
            },
            Model {
                min: 20.,
                max: 20000.,
                resolution: 0.1,
                mapping: Mapping::Logarithmic,
                ..Model::default()
            },
        ] {
            m.configure().unwrap();
            assert_eq!(m.at(0), m.min);
            assert_eq!(m.at(m.ticks), m.max);
            for i in 0..=((m.max - m.min) / m.resolution).round() as i32 {
                m.update((m.min + i as f64 * m.resolution).min(m.max), false)
                    .unwrap();
                assert_eq!(m.at(m.position()), m.value);
            }
        }
    }
    #[test]
    fn entry() {
        let mut m = Model {
            min: -10.,
            max: 10.,
            resolution: 0.001,
            step: 0.5,
            page: 3.,
            unit: "dB".into(),
            ..Model::default()
        };
        m.configure().unwrap();
        for bad in [
            "",
            "NaN",
            "Inf",
            "1e999",
            "1,5",
            "11",
            "--2",
            "3 Hz",
            &"9".repeat(400),
        ] {
            m.begin();
            assert!(m.finish(Some(bad)).is_err());
            assert_eq!(m.value, 0.)
        }
        m.begin();
        assert!(m.finish(Some("-4.2501 dB")).unwrap());
        assert_eq!(m.value, -4.25);
        assert!(m.adjust(m.step));
        assert!(m.adjust(m.page));
        assert_eq!(m.value, -0.75);
        let draft = m.begin().unwrap();
        assert!(!m.update(2., false).unwrap());
        assert!(m.begin().is_none());
        assert!(m.finish(Some(&draft)).unwrap());
        assert!(!m.finish(Some("5")).unwrap());
        m.begin();
        m.update(3., false).unwrap();
        assert!(!m.finish(None).unwrap());
        assert_eq!(m.value, 3.);
        assert!(m.update(m.reset, true).unwrap());
        assert!(!m.update(-0., true).unwrap());
        assert!(!m.value.is_sign_negative());
    }
    #[test]
    fn partial_intervals() {
        for mapping in [Mapping::Linear, Mapping::Logarithmic] {
            let mut m = Model {
                min: 1.,
                max: 10.01,
                resolution: 0.3,
                mapping,
                ..Model::default()
            };
            m.configure().unwrap();
            for i in 0..=30 {
                m.update(1. + i as f64 * 0.3, false).unwrap();
                assert_eq!(m.at(m.position()), m.value)
            }
            m.update(10.01, false).unwrap();
            assert_eq!(m.position(), m.ticks);
            m.resolution = 0.5;
            m.configure().unwrap();
            assert_eq!(m.value, 10.01);
        }
    }
    #[test]
    fn no_display_is_longer_than_the_widest() {
        let mut m = Model {
            min: -60.,
            max: 12.,
            resolution: 0.125,
            precision: 3,
            unit: "dB".into(),
            ..Model::default()
        };
        m.configure().unwrap();
        assert_eq!(m.widest_displays(), ["-00.000 dB", "00.000 dB"]);
        for (min, max, precision) in [(-60., 12., 3), (-0.5, 99.96, 1), (-9.99, 10., 0)] {
            (m.min, m.max, m.precision) = (min, max, precision);
            m.configure().unwrap();
            let longest = m.widest_displays().map(|s| s.len()).into_iter().max();
            for i in 0..=((max - min) / m.resolution) as i32 {
                m.update(min + f64::from(i) * m.resolution, false).unwrap();
                assert!(Some(m.display().len()) <= longest, "{}", m.display());
            }
        }
    }
    #[test]
    fn ranges() {
        let mut m = Model {
            value: 90.,
            max: 10.,
            resolution: 0.3,
            ..Model::default()
        };
        m.configure().unwrap();
        assert_eq!(m.value, 10.);
        m.resolution = 1e-12;
        assert!(m.configure().is_err());
        m.resolution = 1.;
        m.mapping = Mapping::Logarithmic;
        assert!(m.configure().is_err());
    }
}
