//! Recording from the default microphone with cpal, through ALSA, which
//! PipeWire serves (pipewire-alsa). Whisper's 16 kHz mono is asked for first;
//! a device that cannot give it records as it likes and is converted.

use std::process::Command;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};

use crate::audio;

/// A recording under way; `finish` ends it.
pub struct Recording {
    _stream: Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    rate: u32,
    channels: u16,
}

impl Recording {
    pub fn start() -> Result<Recording, String> {
        let device = cpal::default_host().default_input_device().ok_or("no microphone")?;
        let (config, format) = choose(&device)?;
        let samples = Arc::new(Mutex::new(Vec::with_capacity(audio::RATE as usize * 30)));
        let stream = match format {
            SampleFormat::F32 => open::<f32>(&device, config, &samples),
            SampleFormat::I16 => open::<i16>(&device, config, &samples),
            SampleFormat::I32 => open::<i32>(&device, config, &samples),
            SampleFormat::U16 => open::<u16>(&device, config, &samples),
            other => Err(format!("the microphone records {other} samples, which rDictate cannot read")),
        }?;
        stream.play().map_err(|error| format!("the microphone would not start: {error}"))?;
        Ok(Recording { _stream: stream, samples, rate: config.sample_rate, channels: config.channels })
    }

    /// What was heard, at Whisper's rate, in one channel.
    pub fn finish(self) -> Vec<f32> {
        let (rate, channels, samples) = (self.rate, self.channels, Arc::clone(&self.samples));
        drop(self);
        let recorded = std::mem::take(&mut *samples.lock().unwrap());
        audio::resample(&audio::mono(&recorded, channels), rate)
    }
}

/// One channel at 16 kHz if the device has it, floats first; otherwise its
/// own default.
fn choose(device: &cpal::Device) -> Result<(StreamConfig, SampleFormat), String> {
    let readable = [SampleFormat::F32, SampleFormat::I16, SampleFormat::I32, SampleFormat::U16];
    if let Ok(ranges) = device.supported_input_configs() {
        let mut fitting: Vec<_> = ranges
            .filter(|range| range.channels() == 1 && readable.contains(&range.sample_format()))
            .filter_map(|range| range.try_with_sample_rate(audio::RATE))
            .collect();
        fitting.sort_by_key(|config| readable.iter().position(|&format| format == config.sample_format()));
        if let Some(config) = fitting.into_iter().next() {
            return Ok((config.config(), config.sample_format()));
        }
    }
    let config = device.default_input_config().map_err(|error| format!("the microphone: {error}"))?;
    Ok((config.config(), config.sample_format()))
}

fn open<T>(device: &cpal::Device, config: StreamConfig, samples: &Arc<Mutex<Vec<f32>>>) -> Result<Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let samples = Arc::clone(samples);
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                samples.lock().unwrap().extend(data.iter().map(|&sample| f32::from_sample(sample)));
            },
            |_| {},
            None,
        )
        .map_err(|error| format!("the microphone: {error}"))
}

/// A muted microphone records silence; PipeWire says so as recording starts.
pub fn muted() -> bool {
    Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SOURCE@"])
        .output()
        .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).contains("MUTED"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "records a second from the real default microphone"]
    fn the_microphone_records_at_whispers_rate() {
        let recording = Recording::start().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(1));
        let samples = recording.finish();
        // A second, give or take the device's buffering.
        assert!((12_000..=20_000).contains(&samples.len()), "{} samples", samples.len());
        let peak = samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        println!("{} samples, peak {peak}", samples.len());
    }
}
