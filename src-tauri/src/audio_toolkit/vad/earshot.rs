use anyhow::Result;

use super::{VadFrame, VoiceActivityDetector};

pub const EARSHOT_FRAME_SAMPLES: usize = 256;

/// Pure-Rust Earshot VAD adapter.
///
/// Earshot expects exactly 16 ms of mono 16 kHz audio per prediction. The
/// recorder uses `frame_samples()` to configure its resampler accordingly.
pub struct EarshotVad {
    engine: Box<earshot::Detector>,
    threshold: f32,
    clamped_frame: [f32; EARSHOT_FRAME_SAMPLES],
}

impl EarshotVad {
    pub fn new(threshold: f32) -> Result<Self> {
        if !(0.0..=1.0).contains(&threshold) {
            anyhow::bail!("threshold must be between 0.0 and 1.0");
        }

        Ok(Self {
            // Construct directly on the heap: Detector keeps roughly 8 KiB of
            // model state and scratch buffers.
            engine: earshot::Detector::default_boxed(),
            threshold,
            clamped_frame: [0.0; EARSHOT_FRAME_SAMPLES],
        })
    }
}

// Signless IEEE 754 bits sort by magnitude, with every NaN above infinity.
// Once the magnitude exceeds one, only a non-finite value can change the
// decision. Keep scanning from that point and stop at the first invalid sample.
fn needs_clamp(frame: &[f32]) -> Option<bool> {
    let mut magnitudes = frame.iter().map(|sample| sample.abs().to_bits());
    let Some(first) = magnitudes.find(|&bits| bits > 1.0_f32.to_bits()) else {
        return Some(false);
    };
    if first >= f32::INFINITY.to_bits() || magnitudes.any(|bits| bits >= f32::INFINITY.to_bits()) {
        return None;
    }
    Some(true)
}

impl VoiceActivityDetector for EarshotVad {
    fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>> {
        if frame.len() != EARSHOT_FRAME_SAMPLES {
            anyhow::bail!(
                "expected {EARSHOT_FRAME_SAMPLES} samples, got {}",
                frame.len()
            );
        }
        let Some(clamp) = needs_clamp(frame) else {
            anyhow::bail!("Earshot VAD input contained a non-finite sample");
        };

        // cpal produces normalized f32 samples, but resampling a full-scale
        // signal can ring slightly outside [-1, 1]. Earshot documents that
        // range as a precondition and asserts it in debug builds, so clamp only
        // the prediction input while preserving the original audio on output.
        let score = if !clamp {
            self.engine.predict_f32(frame)
        } else {
            for (clamped, sample) in self.clamped_frame.iter_mut().zip(frame) {
                *clamped = sample.clamp(-1.0, 1.0);
            }
            self.engine.predict_f32(&self.clamped_frame)
        };

        if score >= self.threshold {
            Ok(VadFrame::Speech(frame))
        } else {
            Ok(VadFrame::Noise)
        }
    }

    fn frame_samples(&self) -> usize {
        EARSHOT_FRAME_SAMPLES
    }

    fn reset(&mut self) {
        self.engine.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_frame_size() {
        let mut vad = EarshotVad::new(0.5).unwrap();
        assert!(vad.push_frame(&[0.0; EARSHOT_FRAME_SAMPLES - 1]).is_err());
    }

    #[test]
    fn silence_is_not_voice() {
        let mut vad = EarshotVad::new(0.5).unwrap();
        assert!(!vad
            .push_frame(&[0.0; EARSHOT_FRAME_SAMPLES])
            .unwrap()
            .is_speech());
    }

    #[test]
    fn validates_threshold() {
        assert!(EarshotVad::new(-0.1).is_err());
        assert!(EarshotVad::new(1.1).is_err());
    }

    #[test]
    fn clamps_resampler_overshoot_without_changing_output() {
        let mut vad = EarshotVad::new(0.0).unwrap();
        let mut frame = [1.01; EARSHOT_FRAME_SAMPLES];
        frame[0] = -1.01;
        frame[1] = -0.0;
        match vad.push_frame(&frame).unwrap() {
            VadFrame::Speech(output) => {
                assert_eq!(output, frame);
                assert_eq!(output[1].to_bits(), (-0.0_f32).to_bits());
            }
            VadFrame::Noise => panic!("zero threshold should retain the frame"),
        }
        assert_eq!(vad.clamped_frame[0], -1.0);
        assert_eq!(vad.clamped_frame[1].to_bits(), (-0.0_f32).to_bits());
        assert_eq!(vad.clamped_frame[2], 1.0);
    }

    #[test]
    fn magnitude_boundaries_match_normalized_range() {
        let outside = f32::from_bits(1.0_f32.to_bits() + 1);
        assert_eq!(needs_clamp(&[-1.0, -0.0, 0.0, 1.0]), Some(false));
        for sample in [outside, -outside, f32::MAX, f32::MIN] {
            assert_eq!(needs_clamp(&[0.0, sample]), Some(true));
        }
    }

    #[test]
    fn rejects_non_finite_audio() {
        let mut vad = EarshotVad::new(0.5).unwrap();
        let mut frame = [0.0; EARSHOT_FRAME_SAMPLES];
        for invalid in [
            f32::NAN,
            f32::from_bits(0xff80_0001),
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            for index in [0, 1, EARSHOT_FRAME_SAMPLES - 1] {
                frame.fill(1.01);
                frame[index] = invalid;
                assert!(vad.push_frame(&frame).is_err());
                assert_eq!(vad.clamped_frame, [0.0; EARSHOT_FRAME_SAMPLES]);
            }
        }
    }
}
