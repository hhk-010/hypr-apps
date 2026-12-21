//! The recording as Whisper wants it, and whether it is worth transcribing.
//! The microphone gives what it has (often 48 kHz, maybe stereo); Whisper
//! takes 16 kHz mono.

/// Whisper's rate.
pub const RATE: u32 = 16_000;

/// Interleaved frames averaged into one channel.
pub fn mono(samples: &[f32], channels: u16) -> Vec<f32> {
    match channels {
        0 | 1 => samples.to_vec(),
        channels => {
            let channels = usize::from(channels);
            samples.chunks_exact(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32).collect()
        }
    }
}

/// `samples` at `from` Hz brought to Whisper's rate. Going down, each output
/// sample averages the input samples it stands for, which keeps the sounds
/// above the new rate's limit from folding back into speech; going up, it is
/// drawn between its neighbours.
pub fn resample(samples: &[f32], from: u32) -> Vec<f32> {
    if from == RATE || samples.is_empty() || from == 0 {
        return samples.to_vec();
    }
    let step = f64::from(from) / f64::from(RATE);
    let count = (samples.len() as f64 / step).floor() as usize;
    let last = samples.len() - 1;
    (0..count)
        .map(|index| {
            let at = index as f64 * step;
            if step > 1.0 {
                let start = at.floor() as usize;
                let end = ((at + step).floor() as usize).clamp(start + 1, samples.len());
                samples[start..end].iter().sum::<f32>() / (end - start) as f32
            } else {
                let below = (at.floor() as usize).min(last);
                let above = (below + 1).min(last);
                let part = (at - below as f64) as f32;
                samples[below] * (1.0 - part) + samples[above] * part
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Shorter than the shortest press: an accident.
    TooShort,
    /// Nothing loud enough to be speech, or a muted microphone.
    Quiet,
    Speech,
}

/// `samples` at Whisper's rate.
pub fn judge(samples: &[f32], shortest_seconds: f32, quiet_peak: f32) -> Verdict {
    if (samples.len() as f32) < shortest_seconds * RATE as f32 {
        Verdict::TooShort
    } else if samples.iter().all(|sample| sample.abs() < quiet_peak) {
        Verdict::Quiet
    } else {
        Verdict::Speech
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_is_averaged() {
        assert_eq!(mono(&[0.2, 0.4, -1.0, 1.0], 2), vec![0.3, 0.0]);
        assert_eq!(mono(&[0.5, 0.25], 1), vec![0.5, 0.25]);
    }

    #[test]
    fn forty_eight_kilohertz_becomes_a_third_as_many_samples() {
        let second: Vec<f32> = (0..48_000).map(|index| (index % 3) as f32).collect();
        let resampled = resample(&second, 48_000);
        assert_eq!(resampled.len(), 16_000);
        // Each output sample is the mean of the three it replaces.
        assert!(resampled.iter().all(|&sample| (sample - 1.0).abs() < 1e-6));
    }

    #[test]
    fn an_awkward_rate_keeps_the_length_in_time() {
        let samples = vec![0.5; 44_100];
        let resampled = resample(&samples, 44_100);
        assert_eq!(resampled.len(), 16_000);
        assert!(resampled.iter().all(|&sample| (sample - 0.5).abs() < 1e-6));
    }

    #[test]
    fn a_lower_rate_is_drawn_between_neighbours() {
        assert_eq!(resample(&[0.0, 1.0, 0.0, 1.0], 8_000), vec![0.0, 0.5, 1.0, 0.5, 0.0, 0.5, 1.0, 1.0]);
        assert_eq!(resample(&[0.25, 0.5], RATE), vec![0.25, 0.5]);
    }

    #[test]
    fn a_tap_and_silence_are_not_transcribed() {
        assert_eq!(judge(&vec![0.5; 3_000], 0.4, 0.01), Verdict::TooShort);
        assert_eq!(judge(&vec![0.005; 16_000], 0.4, 0.01), Verdict::Quiet);
        let mut speech = vec![0.0; 16_000];
        speech[8_000] = -0.3;
        assert_eq!(judge(&speech, 0.4, 0.01), Verdict::Speech);
    }
}
