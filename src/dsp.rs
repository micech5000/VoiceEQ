use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

pub const RATE: usize = 48_000;
pub const CEILING: f32 = 0.891_250_9; // -1 dBFS

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Controls {
    pub effect: bool,
    pub drive: f32,
    pub voice: f32,
    pub sound: f32,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            effect: true,
            drive: 0.85,
            voice: 1.6,
            sound: 1.25,
        }
    }
}

pub const MAX_GAIN: f32 = 10_000_000.0; // +140 dB of digital gain

// Keep low signals linear. Saturate each source separately before summing so
// a heavily boosted microphone cannot force the MP3 channel into silence.
fn boost(sample: f32, gain: f32) -> f32 {
    let amplified = sample * gain.clamp(0.0, MAX_GAIN);
    let excess = amplified.abs() - 0.60;
    if excess <= 0.0 {
        return amplified;
    }
    let room = CEILING - 0.60;
    (0.60 + room * (excess / room).tanh()).copysign(amplified)
}

// Transposed direct form II. Coefficients are normalized to a0 = 1.
struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Filter {
    fn new(b: [f32; 3], a: [f32; 3]) -> Self {
        Self {
            b: b.map(|x| x / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            z: [0.0; 2],
        }
    }

    fn high_pass(hz: f32) -> Self {
        let (sin, cos) = (TAU * hz / RATE as f32).sin_cos();
        let alpha = sin * std::f32::consts::FRAC_1_SQRT_2;
        let b = (1.0 + cos) / 2.0;
        Self::new([b, -2.0 * b, b], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
    }

    fn peak(hz: f32, gain_db: f32, q: f32) -> Self {
        let (sin, cos) = (TAU * hz / RATE as f32).sin_cos();
        let gain = 10.0_f32.powf(gain_db / 40.0);
        let alpha = sin / (2.0 * q);
        Self::new(
            [1.0 + alpha * gain, -2.0 * cos, 1.0 - alpha * gain],
            [1.0 + alpha / gain, -2.0 * cos, 1.0 - alpha / gain],
        )
    }

    fn process(&mut self, input: f32) -> f32 {
        let output = self.b[0] * input + self.z[0];
        self.z[0] = self.b[1] * input - self.a[0] * output + self.z[1];
        self.z[1] = self.b[2] * input - self.a[1] * output;
        output
    }
}

pub struct Mixer {
    filters: [Filter; 3],
    target: Controls,
    wet: f32,
    drive: f32,
    drive_target: f32,
    voice: f32,
    sound: f32,
    envelope: f32,
    gain: f32,
}

impl Mixer {
    pub fn new(controls: Controls) -> Self {
        let mut mixer = Self {
            filters: [
                Filter::high_pass(90.0),
                Filter::peak(750.0, 5.0, 0.85),
                Filter::peak(4500.0, 4.0, 0.9),
            ],
            target: controls,
            wet: f32::from(controls.effect),
            drive: 1.0,
            drive_target: 1.0,
            voice: controls.voice,
            sound: controls.sound,
            envelope: 0.0,
            gain: 1.0,
        };
        mixer.set(controls);
        mixer.drive = mixer.drive_target;
        mixer
    }

    pub fn set(&mut self, controls: Controls) {
        self.drive_target = 10.0_f32.powf(controls.drive * 2.0);
        self.target = controls;
    }

    pub fn mix(&mut self, mic: f32, mp3: f32) -> f32 {
        // Ramp controls over several milliseconds to avoid clicks during speech.
        self.wet += 0.005 * (f32::from(self.target.effect) - self.wet);
        self.drive += 0.005 * (self.drive_target - self.drive);
        self.voice += 0.005 * (self.target.voice - self.voice);
        self.sound += 0.005 * (self.target.sound - self.sound);

        let mut filtered = mic;
        for filter in &mut self.filters {
            filtered = filter.process(filtered);
        }
        let saturated = (filtered * self.drive).tanh();
        let speed = if saturated.abs() > self.envelope {
            0.01
        } else {
            0.0003
        };
        self.envelope += speed * (saturated.abs() - self.envelope);
        let compressed = saturated / (1.0 + 1.15 * (self.envelope - 0.35).max(0.0));
        let voice = mic + self.wet * (compressed - mic);
        let combined = boost(voice, self.voice) + boost(mp3, self.sound);

        // Instant peak attenuation with a slower, ~80 ms recovery.
        self.gain =
            (self.gain + (1.0 - self.gain) * 0.00026).min(CEILING / combined.abs().max(CEILING));
        (combined * self.gain).clamp(-CEILING, CEILING)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_only_changes_voice() {
        let mut mixer = Mixer::new(Controls {
            sound: 0.6,
            ..Default::default()
        });
        assert_eq!(mixer.mix(0.0, 0.5), 0.3);
        let mut dry = Mixer::new(Controls {
            effect: false,
            voice: 0.8,
            sound: 0.6,
            ..Default::default()
        });
        assert!((dry.mix(0.25, 0.5) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn both_sources_reach_140_db_with_independent_saturation() {
        for (mic, sound) in [(1e-8, 0.0), (0.0, 1e-8)] {
            let mut mixer = Mixer::new(Controls {
                effect: false,
                voice: MAX_GAIN,
                sound: MAX_GAIN,
                ..Default::default()
            });
            assert!((mixer.mix(mic, sound) - 0.1).abs() < 1e-5);
            assert!(mixer.mix(1.0, 1.0).abs() <= CEILING);
        }
        assert_eq!(boost(1.0, 0.0), 0.0);
    }

    #[test]
    fn louder_voice_and_bounded_peaks() {
        let mut mixer = Mixer::new(Controls::default());
        let mut sum = 0.0;
        for i in 0..RATE {
            let voice = 0.08 * (TAU * 220.0 * i as f32 / RATE as f32).sin();
            let out = mixer.mix(voice, 0.0);
            sum += out * out;
        }
        assert!((sum / RATE as f32).sqrt() > 0.2);
        for i in 0..RATE {
            let v = if i % 99 < 40 { 1.0 } else { -1.0 };
            assert!(mixer.mix(v, v).abs() <= CEILING);
        }
    }
}
