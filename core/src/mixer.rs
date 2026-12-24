use std::{ops::Range, sync::Arc};

pub struct Decoded {
    pub rate: u32,
    pub channels: usize,
    pub data: Vec<f32>,
}

pub fn decode_wav(bytes: &[u8]) -> Result<Decoded, String> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub left: f32,
    pub right: f32,
    pub azimuth: f32,
    pub depth: f32,
    pub spread: f32,
    pub eq: bool,
}

impl Default for Placement {
    fn default() -> Self {
        Self { left: 1.0, right: 1.0, azimuth: 0.0, depth: 0.0, spread: 0.0, eq: false }
    }
}

struct OnePole {
    coefficient: f32,
    state: f32,
}

impl OnePole {
    fn new(cutoff: f32, rate: f32) -> Self {
        let cutoff = cutoff.min(rate * 0.45).max(20.0);
        Self { coefficient: 1.0 - (-2.0 * std::f32::consts::PI * cutoff / rate).exp(), state: 0.0 }
    }

    fn process(&mut self, input: f32) -> f32 {
        self.state += self.coefficient * (input - self.state);
        self.state
    }
}

struct SpatialEq {
    distance: OnePole,
    warmth: OnePole,
    head: OnePole,
    distance_gain: f32,
    delay: Vec<f32>,
    delay_position: usize,
    source_left: bool,
    directional: bool,
    ring: Vec<f32>,
    ring_position: usize,
    taps_left: [(usize, f32); 3],
    taps_right: [(usize, f32); 3],
    wet: f32,
}

impl SpatialEq {
    fn new(azimuth: f32, depth: f32, spread: f32, rate: f32) -> Self {
        let side = azimuth.abs().clamp(0.0, 1.0);
        let depth = depth.clamp(0.0, 1.0);
        let spread = spread.clamp(0.0, 1.0);
        let distance_cutoff = 13000.0 * (8000.0f32 / 13000.0).powf(depth);
        let head_cutoff = 18000.0 * (2800.0f32 / 18000.0).powf(side);
        let delay_len = (side * 0.00066 * rate).round() as usize;
        let reflection = 0.12 + 0.10 * depth;
        let scale = 1.0 + 0.3 * spread + 0.2 * depth;
        let tap = |ms: f32, gain: f32| (((ms * scale * 0.001 * rate) as usize).max(1), gain * reflection);
        Self {
            distance: OnePole::new(distance_cutoff, rate),
            warmth: OnePole::new(260.0, rate),
            head: OnePole::new(head_cutoff, rate),
            distance_gain: 1.0 - 0.18 * depth,
            delay: vec![0.0; delay_len],
            delay_position: 0,
            source_left: azimuth < 0.0,
            directional: side > 0.0,
            ring: vec![0.0; (0.12 * rate) as usize + 8],
            ring_position: 0,
            taps_left: [tap(4.0, 0.9), tap(11.0, 0.7), tap(19.0, 0.5)],
            taps_right: [tap(6.0, 0.9), tap(14.0, 0.7), tap(23.0, 0.5)],
            wet: 0.07 + 0.10 * depth,
        }
    }

    fn reflections(&self, taps: &[(usize, f32); 3]) -> f32 {
        let len = self.ring.len();
        taps.iter().map(|(delay, gain)| self.ring[(self.ring_position + len - delay) % len] * gain).sum()
    }

    fn process(&mut self, left: f32, right: f32) -> (f32, f32, f32) {
        let mono = (left + right) * 0.5;
        let body = (self.distance.process(mono) + 0.16 * self.warmth.process(mono)) * self.distance_gain;
        let len = self.ring.len();
        self.ring[self.ring_position] = body;
        self.ring_position = (self.ring_position + 1) % len;
        let reflected_left = self.reflections(&self.taps_left);
        let reflected_right = self.reflections(&self.taps_right);
        let (direct_left, direct_right) = if self.directional {
            let delayed = if self.delay.is_empty() {
                body
            } else {
                let out = self.delay[self.delay_position];
                self.delay[self.delay_position] = body;
                self.delay_position = (self.delay_position + 1) % self.delay.len();
                out
            };
            let far = self.head.process(delayed);
            if self.source_left { (body, far) } else { (far, body) }
        } else {
            (body, body)
        };
        (direct_left + reflected_left, direct_right + reflected_right, body * self.wet)
    }
}

struct Comb {
    buffer: Vec<f32>,
    index: usize,
    store: f32,
    feedback: f32,
    damping: f32,
}

impl Comb {
    fn new(length: usize, feedback: f32, damping: f32) -> Self {
        Self { buffer: vec![0.0; length.max(2)], index: 0, store: 0.0, feedback, damping }
    }

    fn process(&mut self, input: f32) -> f32 {
        let out = self.buffer[self.index];
        self.store = out * (1.0 - self.damping) + self.store * self.damping;
        self.buffer[self.index] = input + self.store * self.feedback;
        self.index = (self.index + 1) % self.buffer.len();
        out
    }
}

struct Allpass {
    buffer: Vec<f32>,
    index: usize,
}

impl Allpass {
    fn new(length: usize) -> Self {
        Self { buffer: vec![0.0; length.max(2)], index: 0 }
    }

    fn process(&mut self, input: f32) -> f32 {
        let stored = self.buffer[self.index];
        let out = stored - input;
        self.buffer[self.index] = input + stored * 0.5;
        self.index = (self.index + 1) % self.buffer.len();
        out
    }
}

pub struct Reverb {
    predelay: Vec<f32>,
    predelay_position: usize,
    combs_left: Vec<Comb>,
    combs_right: Vec<Comb>,
    allpass_left: [Allpass; 2],
    allpass_right: [Allpass; 2],
}

impl Reverb {
    pub fn new(rate: u32) -> Self {
        let scale = rate.max(1) as f32 / 44100.0;
        let size = |samples: usize| (samples as f32 * scale) as usize;
        let lengths = [1116usize, 1188, 1277, 1356];
        let comb = |extra: usize| lengths.iter().map(|length| Comb::new(size(length + extra), 0.72, 0.5)).collect::<Vec<_>>();
        Self {
            predelay: vec![0.0; size(441)],
            predelay_position: 0,
            combs_left: comb(0),
            combs_right: comb(41),
            allpass_left: [Allpass::new(size(556)), Allpass::new(size(441))],
            allpass_right: [Allpass::new(size(556 + 31)), Allpass::new(size(441 + 31))],
        }
    }

    pub fn process(&mut self, send: f32) -> (f32, f32) {
        let delayed = self.predelay[self.predelay_position];
        self.predelay[self.predelay_position] = send;
        self.predelay_position = (self.predelay_position + 1) % self.predelay.len();
        let input = delayed * 0.1;
        let mut left: f32 = self.combs_left.iter_mut().map(|comb| comb.process(input)).sum();
        let mut right: f32 = self.combs_right.iter_mut().map(|comb| comb.process(input)).sum();
        for stage in self.allpass_left.iter_mut() { left = stage.process(left); }
        for stage in self.allpass_right.iter_mut() { right = stage.process(right); }
        (left, right)
    }
}

impl Decoded {
    fn frames(&self) -> usize { self.data.len() / self.channels }

    /// 크기가 고른 가운데 구간(프레임). 서서히 커지고 작아지는 앞뒤를 뺀다.
    fn steady(&self) -> Range<usize> {
        const WINDOW_SECONDS: f32 = 0.05;
        let window = ((self.rate as f32 * WINDOW_SECONDS) as usize).max(1);
        let levels: Vec<f32> = self.data.chunks_exact(window * self.channels).map(|part| (part.iter().map(|x| x * x).sum::<f32>() / part.len() as f32).sqrt()).collect();
        let mut sorted = levels.clone();
        sorted.sort_by(f32::total_cmp);
        let Some(loud) = sorted.get(sorted.len() * 3 / 4) else { return 0..self.frames() };
        let (mut best, mut start) = (0..0, 0);
        for (index, level) in levels.iter().enumerate() {
            if *level < loud * 0.7 { start = index + 1; }
            else if index + 1 - start > best.len() { best = start..index + 1; }
        }
        best.start * window..best.end * window
    }
}

/// 소리 하나를 앞으로 읽어 가는 자리.
struct Cursor { sound: Arc<Decoded>, position: f64, step: f64 }

impl Cursor {
    fn new(sound: Arc<Decoded>, start: usize, device_rate: f32) -> Self {
        let step = sound.rate as f64 / device_rate as f64;
        Self { sound, position: start as f64, step }
    }

    fn frame_at(&self, index: usize) -> (f32, f32) {
        if self.sound.channels == 1 {
            let value = self.sound.data[index];
            (value, value)
        } else {
            (self.sound.data[index * 2], self.sound.data[index * 2 + 1])
        }
    }

    fn next(&mut self) -> Option<(f32, f32)> {
        let index = self.position as usize;
        let frames = self.sound.frames();
        if index >= frames { return None; }
        let fraction = (self.position - index as f64) as f32;
        let (l0, r0) = self.frame_at(index);
        let (l1, r1) = self.frame_at((index + 1).min(frames - 1));
        self.position += self.step;
        Some((l0 + (l1 - l0) * fraction, r0 + (r1 - r0) * fraction))
    }
}

/// 이어지는 소리가 다음 소식 없이 유지되는 시간과, 조각을 겹치는 시간, 끝날 때 줄어드는 시간(초).
const HOLD_SECONDS: f32 = 0.7;
const CROSSFADE_SECONDS: f32 = 0.08;
const RELEASE_SECONDS: f32 = 0.12;

/// 펜을 긋는 동안 이어지는 소리. 첫 소리의 시작 부분을 한 번 내고, 여러 파일의 고른 가운데에서 매번 다른 조각을 골라 겹쳐 잇는다.
struct Held {
    owner: i64,
    sounds: Vec<(Arc<Decoded>, Range<usize>)>,
    /// 지금 조각과 남은 프레임, 겹쳐 들어오는 다음 조각.
    current: (Cursor, usize),
    incoming: Option<(Cursor, usize)>,
    rate: f32,
    remaining: usize,
    envelope: f32,
    random: u32,
}

impl Held {
    fn new(owner: i64, sounds: Vec<Arc<Decoded>>, rate: f32, random: u32) -> Self {
        let sounds: Vec<_> = sounds.into_iter().map(|sound| { let steady = sound.steady(); (sound, steady) }).collect();
        let (first, steady) = &sounds[0];
        let length = (steady.end as f32 / first.rate as f32 * rate) as usize;
        let current = (Cursor::new(first.clone(), 0, rate), length);
        Self { owner, current, incoming: None, rate, remaining: (HOLD_SECONDS * rate) as usize, envelope: 1.0, random: random | 1, sounds }
    }

    fn below(&mut self, n: usize) -> usize {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random as usize % n.max(1)
    }

    /// 고른 구간에서 0.2~0.4초짜리 조각을 아무 데나 고른다.
    fn grain(&mut self) -> (Cursor, usize) {
        let pick = self.below(self.sounds.len());
        let (sound, steady) = self.sounds[pick].clone();
        let shortest = (sound.rate as usize / 5).min(steady.len());
        let length = shortest + self.below((sound.rate as usize * 2 / 5).min(steady.len()) - shortest + 1);
        let start = steady.start + self.below(steady.len() - length + 1);
        let frames = (length as f32 / sound.rate as f32 * self.rate) as usize;
        (Cursor::new(sound, start, self.rate), frames)
    }

    fn next(&mut self) -> Option<(f32, f32)> {
        if self.remaining > 0 { self.remaining -= 1; } else { self.envelope -= 1.0 / (RELEASE_SECONDS * self.rate); }
        if self.envelope <= 0.0 { return None; }
        let fade = (CROSSFADE_SECONDS * self.rate) as usize;
        let (mut left, mut right) = self.current.0.next().unwrap_or_default();
        if self.current.1 <= fade {
            if self.incoming.is_none() { self.incoming = Some(self.grain()); }
            let (out, into) = (self.current.1 as f32 / fade as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
            if let Some((cursor, frames)) = &mut self.incoming {
                let (l, r) = cursor.next().unwrap_or_default();
                *frames = frames.saturating_sub(1);
                (left, right) = (left * out + l * into, right * out + r * into);
            }
        }
        self.current.1 = self.current.1.saturating_sub(1);
        if self.current.1 == 0 && let Some(next) = self.incoming.take() { self.current = next; }
        Some((left * self.envelope, right * self.envelope))
    }
}

enum Source { Once(Cursor), Held(Held) }

pub struct Voice {
    source: Source,
    gain: f32,
    left: f32,
    right: f32,
    eq: Option<SpatialEq>,
    tail: usize,
}

impl Voice {
    pub fn new(sound: Arc<Decoded>, device_rate: u32, gain: f32, placement: Placement) -> Self {
        let source = Source::Once(Cursor::new(sound, 0, device_rate.max(1) as f32));
        Self::with_source(source, device_rate, gain, placement)
    }

    /// `owner`가 긋는 동안 이어지는 소리. `sounds`의 첫 소리로 시작한다.
    pub fn held(owner: i64, sounds: Vec<Arc<Decoded>>, device_rate: u32, gain: f32, placement: Placement, random: u32) -> Self {
        Self::with_source(Source::Held(Held::new(owner, sounds, device_rate.max(1) as f32, random)), device_rate, gain, placement)
    }

    fn with_source(source: Source, device_rate: u32, gain: f32, placement: Placement) -> Self {
        let eq = placement.eq.then(|| SpatialEq::new(placement.azimuth, placement.depth, placement.spread, device_rate.max(1) as f32));
        Self { source, gain, left: placement.left.clamp(0.0, 1.0), right: placement.right.clamp(0.0, 1.0), tail: if placement.eq { (device_rate as f32 * 0.12) as usize } else { 0 }, eq }
    }

    /// `owner`의 이어지는 소리를 더 유지한다. 그런 소리가 없거나 이미 줄어들고 있으면 false.
    pub fn extend(&mut self, owner: i64) -> bool {
        let Source::Held(held) = &mut self.source else { return false };
        if held.owner != owner || held.envelope < 1.0 || held.remaining == 0 { return false; }
        held.remaining = (HOLD_SECONDS * held.rate) as usize;
        true
    }

    /// `owner`의 이어지는 소리를 부드럽게 끝낸다.
    pub fn release(&mut self, owner: i64) {
        if let Source::Held(held) = &mut self.source && held.owner == owner { held.remaining = 0; }
    }

    fn next_frame(&mut self) -> Option<(f32, f32, f32)> {
        let frame = match &mut self.source { Source::Once(cursor) => cursor.next(), Source::Held(held) => held.next() };
        let Some((left, right)) = frame else {
            if self.tail == 0 {
                return None;
            }
            self.tail -= 1;
            let (left, right, wet) = self.eq.as_mut().map(|eq| eq.process(0.0, 0.0)).unwrap_or((0.0, 0.0, 0.0));
            return Some((left * self.left, right * self.right, wet));
        };
        let (mut left, mut right) = (left * self.gain, right * self.gain);
        let mut wet = 0.0;
        if let Some(eq) = self.eq.as_mut() {
            (left, right, wet) = eq.process(left, right);
        }
        Some((left * self.left, right * self.right, wet))
    }
}

pub fn mix_frame_wet(voices: &mut Vec<Voice>) -> (f32, f32, f32) {
    let mut left = 0.0f32;
    let mut right = 0.0f32;
    let mut wet = 0.0f32;
    voices.retain_mut(|voice| match voice.next_frame() {
        Some((l, r, w)) => {
            left += l;
            right += r;
            wet += w;
            true
        }
        None => false,
    });
    (left, right, wet)
}

#[cfg(test)]
fn mix_frame(voices: &mut Vec<Voice>) -> (f32, f32) {
    let (left, right, _) = mix_frame_wet(voices);
    (left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let spec = hound::WavSpec { channels, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut cursor = std::io::Cursor::new(Vec::new());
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
    fn a_held_sound_stays_even_until_released() {
        // 앞뒤 0.2초가 서서히 커지고 작아지는 0.8초짜리 잡음 둘
        let noise = |mut seed: u32| {
            let samples: Vec<i16> = (0..35280).map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (((seed >> 16) as i16 / 8) as f32 * (i.min(35280 - i) as f32 / 8820.0).min(1.0)) as i16
            }).collect();
            Arc::new(decode_wav(&wav(44100, 1, &samples)).unwrap())
        };
        let sounds = vec![noise(1), noise(2)];
        let steady = sounds[0].steady();
        assert!(steady.start > 4000 && steady.end < 31500 && steady.len() > 17000, "{steady:?}");
        let mut voices = vec![Voice::held(3, sounds, 48000, 1.0, Placement::default(), 7)];
        let level = |voices: &mut Vec<Voice>| ((0..4800).map(|_| mix_frame(voices).0.powi(2)).sum::<f32>() / 4800.0).sqrt();
        let levels: Vec<f32> = (0..50).map(|_| { assert!(voices[0].extend(3)); level(&mut voices) }).collect();
        let (low, high) = levels[3..].iter().fold((f32::MAX, 0.0f32), |(low, high), x| (low.min(*x), high.max(*x)));
        assert!(high / low < 1.35, "5초 동안 크기가 고르다: {low} {high}");
        assert!(!voices[0].extend(4), "다른 사람의 소리");
        voices[0].release(3);
        assert!(!voices[0].extend(3));
        level(&mut voices);
        level(&mut voices);
        assert!(voices.is_empty(), "떼면 0.12초 뒤 끝난다");
    }

    #[test]
    fn a_held_sound_ends_without_news() {
        let sound = Arc::new(decode_wav(&wav(44100, 1, &vec![8192; 22050])).unwrap());
        let mut voices = vec![Voice::held(1, vec![sound], 48000, 1.0, Placement::default(), 7)];
        let frames = (0..96000).take_while(|_| { mix_frame(&mut voices); !voices.is_empty() }).count();
        assert!((38000..40500).contains(&frames), "{frames}");
    }

    #[test]
    fn plays_to_end_and_resamples() {
        let sound = Arc::new(decode_wav(&wav(24000, 1, &vec![8192; 240])).unwrap());
        let mut voices = vec![Voice::new(sound, 48000, 1.0, Placement::default())];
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
        let mut voices = vec![Voice::new(sound.clone(), 44100, 1.0, Placement::default()), Voice::new(sound, 44100, 1.0, Placement::default())];
        let (l, _) = mix_frame(&mut voices);
        assert_eq!(l, 1.0);
    }

    fn render(samples: &[i16], placement: Placement, frames: usize) -> Vec<(f32, f32)> {
        let sound = Arc::new(decode_wav(&wav(48000, 1, samples)).unwrap());
        let mut voices = vec![Voice::new(sound, 48000, 1.0, placement)];
        (0..frames).map(|_| mix_frame(&mut voices)).collect()
    }

    #[test]
    fn balance_scales_channels_independently() {
        let placement = Placement { left: 1.0, right: 0.5, ..Placement::default() };
        let out = render(&[16384; 8], placement, 4);
        assert!((out[2].0 - 0.5).abs() < 1e-4);
        assert!((out[2].1 - 0.25).abs() < 1e-4);
    }

    #[test]
    fn default_placement_is_transparent() {
        let out = render(&[16384; 8], Placement::default(), 4);
        assert!((out[1].0 - 0.5).abs() < 1e-4 && (out[1].1 - 0.5).abs() < 1e-4);
    }

    #[test]
    fn eq_attenuates_highs_with_distance_and_head_shadow() {
        let buzz: Vec<i16> = (0..400).map(|i| if i % 2 == 0 { 20000 } else { -20000 }).collect();
        let flat = render(&buzz, Placement::default(), 300);
        let far = render(&buzz, Placement { azimuth: 1.0, depth: 1.0, eq: true, ..Placement::default() }, 300);
        let energy = |frames: &[(f32, f32)], pick_left: bool| frames[100..].iter().map(|f| if pick_left { f.0 * f.0 } else { f.1 * f.1 }).sum::<f32>();
        assert!(energy(&far, true) < energy(&flat, true) * 0.05);
        assert!(energy(&far, false) < energy(&flat, false) * 0.5);
        assert!(energy(&far, true) < energy(&far, false));
    }

    #[test]
    fn eq_delays_the_far_ear() {
        let mut impulse = vec![0i16; 200];
        impulse[0] = 30000;
        let out = render(&impulse, Placement { azimuth: 1.0, eq: true, ..Placement::default() }, 80);
        assert!(out[0].1.abs() > 0.01);
        assert!(out[0].0.abs() < 1e-6);
        let first_far = out.iter().position(|f| f.0.abs() > 0.001).unwrap();
        assert!(first_far >= 25, "{first_far}");
    }

    #[test]
    fn eq_is_symmetric_for_the_other_side() {
        let mut impulse = vec![0i16; 200];
        impulse[0] = 30000;
        let out = render(&impulse, Placement { azimuth: -1.0, eq: true, ..Placement::default() }, 80);
        assert!(out[0].0.abs() > 0.01);
        assert!(out[0].1.abs() < 1e-6);
    }

    #[test]
    fn eq_without_direction_does_not_lean() {
        let mut state = 88172645463325252u64;
        let noise: Vec<i16> = (0..4000).map(|_| { state ^= state << 13; state ^= state >> 7; state ^= state << 17; ((state >> 40) as i16) / 2 }).collect();
        for depth in [0.0f32, 0.5, 1.0] {
            for spread in [0.0f32, 0.33, 1.0] {
                let out = render(&noise, Placement { depth, spread, eq: true, ..Placement::default() }, 4000);
                let left: f32 = out.iter().map(|f| f.0 * f.0).sum();
                let right: f32 = out.iter().map(|f| f.1 * f.1).sum();
                assert!(((left - right) / (left + right)).abs() < 0.05, "{depth} {spread} {left} {right}");
            }
        }
    }

    #[test]
    fn eq_adds_reflections_after_the_direct_sound() {
        let mut impulse = vec![0i16; 100];
        impulse[0] = 30000;
        let dry = render(&impulse, Placement::default(), 3000);
        let wet = render(&impulse, Placement { depth: 0.5, eq: true, ..Placement::default() }, 3000);
        let late = |frames: &[(f32, f32)]| frames[200..].iter().map(|f| f.0 * f.0 + f.1 * f.1).sum::<f32>();
        assert!(late(&dry) < 1e-6);
        assert!(late(&wet) > 1e-3);
        assert!(wet.iter().any(|f| (f.0 - f.1).abs() > 1e-3));
    }

    #[test]
    fn reverb_tail_decays_and_stays_bounded() {
        let mut reverb = Reverb::new(48000);
        let mut peak = 0.0f32;
        let mut early = 0.0f32;
        let mut late = 0.0f32;
        for i in 0..48000 * 4 {
            let (l, r) = reverb.process(if i < 4800 { 0.3 } else { 0.0 });
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
            if (9600..19200).contains(&i) { early += l * l; }
            if (144000..153600).contains(&i) { late += l * l; }
        }
        println!("peak {peak} early {early} late {late}");
        assert!(peak < 1.5);
        assert!(early > 1e-4);
        assert!(late < early * 0.2);
    }
}
