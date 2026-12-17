use crate::dsp::*;
use cpal::{traits::*, *};
use std::f64::consts::TAU;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Default)]
pub struct Params {
    pub values: [AtomicU64; 5],
    pub kind: AtomicUsize,
    pub source: AtomicUsize,
    pub bypass: AtomicBool,
    pub stop: AtomicBool,
    pub silent: AtomicBool,
    pub failed: AtomicBool,
}
impl Params {
    pub fn set(&self, i: usize, v: f64) {
        self.values[i].store(v.to_bits(), Relaxed)
    }
}
#[derive(Clone)]
pub struct Wave {
    rate: f64,
    samples: Arc<Vec<f64>>,
}
impl Wave {
    pub fn read(path: &str) -> Result<Self> {
        let mut r = hound::WavReader::open(path)?;
        let spec = r.spec();
        if r.duration() == 0 || r.duration() > 16_000_000 || spec.sample_rate == 0 {
            return Err("Choose a nonempty WAV with up to 16 million frames".into());
        }
        let mut samples = Vec::with_capacity(r.duration() as usize);
        let scale = 2f64.powi(spec.bits_per_sample as i32 - 1);
        let mut sum = 0.;
        let ch = spec.channels as usize;
        let decoded: Box<dyn Iterator<Item = hound::Result<f64>> + '_> = match spec.sample_format {
            hound::SampleFormat::Int => {
                Box::new(r.samples::<i32>().map(|v| v.map(|x| x as f64 / scale)))
            }
            hound::SampleFormat::Float => Box::new(r.samples::<f32>().map(|v| v.map(f64::from))),
        };
        for (i, v) in decoded.enumerate() {
            let v = v?;
            sum += if v.is_finite() { v.clamp(-1., 1.) } else { 0. };
            if (i + 1) % ch == 0 {
                samples.push(sum / ch as f64);
                sum = 0.
            }
        }
        if samples.is_empty() {
            return Err("Empty file".into());
        }
        Ok(Self {
            rate: spec.sample_rate as f64,
            samples: Arc::new(samples),
        })
    }
    fn next(&self, pos: &mut f64, rate: f64) -> f64 {
        let n = self.samples.len();
        let i = *pos as usize;
        let a = self.samples[i];
        let x = a + (self.samples[(i + 1) % n] - a) * pos.fract();
        *pos = (*pos + self.rate / rate) % n as f64;
        x
    }
}
pub fn play(device: &Device, p: Arc<Params>, wave: Option<Wave>) -> Result<Stream> {
    let cfg = device.default_output_config()?;
    if cfg.sample_rate() < 100 || cfg.channels() == 0 {
        return Err("Invalid audio format".into());
    }
    if p.source.load(Relaxed) == 3 && wave.is_none() {
        return Err("Choose a WAV file first".into());
    }
    p.stop.store(false, Relaxed);
    p.silent.store(false, Relaxed);
    p.failed.store(false, Relaxed);
    match cfg.sample_format() {
        SampleFormat::F32 => stream::<f32>(device, cfg.into(), p, wave),
        SampleFormat::F64 => stream::<f64>(device, cfg.into(), p, wave),
        SampleFormat::I16 => stream::<i16>(device, cfg.into(), p, wave),
        SampleFormat::I32 => stream::<i32>(device, cfg.into(), p, wave),
        SampleFormat::U16 => stream::<u16>(device, cfg.into(), p, wave),
        _ => Err("Unsupported output sample format".into()),
    }
}
fn stream<T: SizedSample + FromSample<f32>>(
    device: &Device,
    cfg: StreamConfig,
    p: Arc<Params>,
    wave: Option<Wave>,
) -> Result<Stream> {
    let errors = p.clone();
    let rate = cfg.sample_rate as f64;
    let channels = cfg.channels as usize;
    let speed = 1. - (-200. / rate).exp();
    let mut filter = Filter::default();
    let mut seed = 123456789u32;
    let mut pink = [0.; 3];
    let mut pos = 0.;
    let mut phase = 0_f64;
    let mut level = 0_f64;
    let mut dry = 0.;
    let mut freq = f64::from_bits(p.values[4].load(Relaxed));
    let source = p.source.load(Relaxed);
    let stream = device.build_output_stream(
        cfg,
        move |out: &mut [T], _| {
            let [hz, db, q, vol, sine] =
                std::array::from_fn(|i| f64::from_bits(p.values[i].load(Relaxed)));
            let target = coefficients(p.kind.load(Relaxed), hz, db, q, rate);
            let stop = p.stop.load(Relaxed);
            let gain = if stop { 0. } else { amplitude(vol.min(0.)) };
            let bypass = u8::from(p.bypass.load(Relaxed)) as f64;
            let silent = stop && level < 0.00001;
            for frame in out.chunks_mut(channels) {
                level += speed * (gain - level);
                dry += speed * (bypass - dry);
                freq += speed * (sine.min(limit(rate)) - freq);
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let white = seed as f64 / u32::MAX as f64 * 2. - 1.;
                let x = match source {
                    0 => {
                        pink[0] = 0.99765 * pink[0] + white * 0.099046;
                        pink[1] = 0.963 * pink[1] + white * 0.2965164;
                        pink[2] = 0.57 * pink[2] + white * 1.0526913;
                        (pink.iter().sum::<f64>() + white * 0.1848) * 0.15
                    }
                    1 => white,
                    2 => {
                        phase = (phase + TAU * freq / rate) % TAU;
                        phase.sin()
                    }
                    _ => wave.as_ref().map_or(0., |w| w.next(&mut pos, rate)),
                };
                let y = filter.process(x * 0.25, target, speed, dry, level);
                frame.fill(T::from_sample(y as f32))
            }
            if silent {
                p.silent.store(true, Relaxed)
            }
        },
        move |_| errors.failed.store(true, Relaxed),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wav_loop_and_downmix() {
        for format in [hound::SampleFormat::Float, hound::SampleFormat::Int] {
            let path = std::env::temp_dir()
                .join(format!("exact-eq-{}-{format:?}.wav", std::process::id()));
            let mut file = hound::WavWriter::create(
                &path,
                hound::WavSpec {
                    channels: 2,
                    sample_rate: 24000,
                    bits_per_sample: if format == hound::SampleFormat::Float {
                        32
                    } else {
                        16
                    },
                    sample_format: format,
                },
            )
            .unwrap();
            for x in [0.5_f32, 0., -0.5, 0.] {
                if format == hound::SampleFormat::Float {
                    file.write_sample(x).unwrap()
                } else {
                    file.write_sample((x * 32768.) as i16).unwrap()
                }
            }
            file.finalize().unwrap();
            let wave = Wave::read(path.to_str().unwrap()).unwrap();
            std::fs::remove_file(path).unwrap();
            let mut pos = 0.;
            for expected in [0.25, 0., -0.25, 0., 0.25] {
                assert_eq!(wave.next(&mut pos, 48000.), expected)
            }
        }
    }
}
