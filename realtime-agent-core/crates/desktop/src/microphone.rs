//! The microphone the system's sound settings choose, open only while the user speaks.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};
use ra_shell::listening::{Lost, Sound, Take};
use ra_words::{Wording, say};

use super::system::System;

struct Microphone {
    // Dropped, it is closed.
    _stream: Stream,
    rate: u32,
}

impl Sound for Microphone {
    fn rate(&self) -> u32 {
        self.rate
    }
}

pub fn open<S: System>(take: Take, lost: Lost) -> Result<Box<dyn Sound>, Wording> {
    let device = cpal::default_host().default_input_device();
    let device = device.ok_or_else(|| S::no_microphone(None))?;
    let said = |error: cpal::Error| S::no_microphone(Some(error.to_string()));
    let config = device.default_input_config().map_err(said)?;
    let format = config.sample_format();
    let config: StreamConfig = config.into();
    let stream = match format {
        SampleFormat::F32 => stream::<f32>(&device, &config, take, lost),
        SampleFormat::I16 => stream::<i16>(&device, &config, take, lost),
        SampleFormat::I32 => stream::<i32>(&device, &config, take, lost),
        SampleFormat::U8 => stream::<u8>(&device, &config, take, lost),
        other => {
            return Err(say!("sound.other_form", form = other.to_string()));
        }
    }
    .map_err(said)?;
    stream.play().map_err(said)?;
    Ok(Box::new(Microphone {
        _stream: stream,
        rate: config.sample_rate,
    }))
}

fn stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut take: Take,
    mut lost: Lost,
) -> Result<Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let mut mixed: Vec<f32> = Vec::new();
    let hear = move |samples: &[T], _: &_| {
        mixed.clear();
        mixed.extend(samples.chunks_exact(channels).map(|frame| {
            let sum: f32 = frame.iter().map(|one| f32::from_sample(*one)).sum();
            sum / channels as f32
        }));
        take(&mixed);
    };
    // It is unplugged, or the system has another as the usual one now, which this stream does not follow.
    let gone = move |error: cpal::Error| {
        use ErrorKind::{DeviceNotAvailable, StreamInvalidated};
        if matches!(error.kind(), DeviceNotAvailable | StreamInvalidated) {
            lost();
        }
    };
    device.build_input_stream(*config, hear, gone, None)
}
