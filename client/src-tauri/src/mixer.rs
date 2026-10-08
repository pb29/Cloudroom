use std::{io::Cursor, sync::Arc};

pub struct Decoded {
    pub rate: u32,
    pub channels: usize,
    pub data: Vec<f32>,
}

pub fn decode_wav(bytes: &[u8]) -> Result<Decoded, String> {
    let mut reader = hound::WavReader::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let source_channels = spec.channels.max(1) as usize;
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>().map_err(|e| e.to_string())?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1i64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|sample| sample.map(|value| value as f32 * scale))
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        }
    };
    if samples.is_empty() {
        return Err("empty_sound".into());
    }
    if source_channels == 1 {
        return Ok(Decoded { rate: spec.sample_rate, channels: 1, data: samples });
    }
    let mut data = Vec::with_capacity(samples.len() / source_channels * 2);
    for frame in samples.chunks_exact(source_channels) {
        data.push(frame[0]);
        data.push(frame[1]);
    }
    Ok(Decoded { rate: spec.sample_rate, channels: 2, data })
}

pub struct Voice {
    sound: Arc<Decoded>,
    position: f64,
    step: f64,
    gain: f32,
}

impl Voice {
    pub fn new(sound: Arc<Decoded>, device_rate: u32, gain: f32) -> Self {
        let step = sound.rate as f64 / device_rate.max(1) as f64;
        Self { sound, position: 0.0, step, gain }
    }

    fn frame_at(&self, index: usize) -> (f32, f32) {
        if self.sound.channels == 1 {
            let value = self.sound.data[index];
            (value, value)
        } else {
            (self.sound.data[index * 2], self.sound.data[index * 2 + 1])
        }
    }

    fn next_frame(&mut self) -> Option<(f32, f32)> {
        let frames = self.sound.data.len() / self.sound.channels;
        let index = self.position as usize;
        if index >= frames {
            return None;
        }
        let fraction = (self.position - index as f64) as f32;
        let (l0, r0) = self.frame_at(index);
        let (l1, r1) = self.frame_at((index + 1).min(frames - 1));
        self.position += self.step;
        Some(((l0 + (l1 - l0) * fraction) * self.gain, (r0 + (r1 - r0) * fraction) * self.gain))
    }
}

pub fn mix_frame(voices: &mut Vec<Voice>) -> (f32, f32) {
    let mut left = 0.0f32;
    let mut right = 0.0f32;
    voices.retain_mut(|voice| match voice.next_frame() {
        Some((l, r)) => {
            left += l;
            right += r;
            true
        }
        None => false,
    });
    (left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let spec = hound::WavSpec { channels, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = hound::WavWriter::new(&mut cursor, spec).unwrap();
            for sample in samples { writer.write_sample(*sample).unwrap(); }
            writer.finalize().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn decodes_mono_and_stereo() {
        let mono = decode_wav(&wav(44100, 1, &[16384, -16384])).unwrap();
        assert_eq!((mono.channels, mono.rate, mono.data.len()), (1, 44100, 2));
        assert!((mono.data[0] - 0.5).abs() < 1e-4);
        let stereo = decode_wav(&wav(48000, 2, &[16384, -16384, 0, 0])).unwrap();
        assert_eq!((stereo.channels, stereo.data.len()), (2, 4));
        assert!((stereo.data[1] + 0.5).abs() < 1e-4);
        assert!(decode_wav(b"nope").is_err());
    }

    #[test]
    fn plays_to_end_and_resamples() {
        let sound = Arc::new(decode_wav(&wav(24000, 1, &vec![8192; 240])).unwrap());
        let mut voices = vec![Voice::new(sound, 48000, 1.0)];
        let mut frames = 0;
        while !voices.is_empty() {
            let (l, r) = mix_frame(&mut voices);
            assert!(l.abs() <= 1.0 && r.abs() <= 1.0);
            frames += 1;
            assert!(frames < 10_000);
        }
        assert!((frames as i32 - 480).abs() <= 2, "{frames}");
    }

    #[test]
    fn sums_and_clips() {
        let sound = Arc::new(decode_wav(&wav(44100, 1, &[30000; 10])).unwrap());
        let mut voices = vec![Voice::new(sound.clone(), 44100, 1.0), Voice::new(sound, 44100, 1.0)];
        let (l, _) = mix_frame(&mut voices);
        assert_eq!(l, 1.0);
    }
}
