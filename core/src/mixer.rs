use std::{collections::VecDeque, sync::{Arc, OnceLock, atomic::{AtomicU32, Ordering}}};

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

/// 이어지는 소리가 다음 소식 없이 유지되는 시간과, 끝날 때 줄어드는 시간(초).
const HOLD_SECONDS: f32 = 0.7;
const RELEASE_SECONDS: f32 = 0.12;

/// 이 컴퓨터의 펜이 움직이는 속도(가로, 세로). 입력 스레드가 쓰고 소리 스레드가 읽는다.
pub(crate) struct PenMotion { velocity: [AtomicU32; 2], news: AtomicU32 }
pub(crate) static PEN_MOTION: PenMotion = PenMotion { velocity: [AtomicU32::new(0), AtomicU32::new(0)], news: AtomicU32::new(0) };

impl PenMotion {
    pub(crate) fn set(&self, velocity: [f32; 2]) {
        for (slot, value) in self.velocity.iter().zip(velocity) { slot.store(value.to_bits(), Ordering::Relaxed); }
        self.news.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn get(&self) -> [f32; 2] { [0, 1].map(|axis| f32::from_bits(self.velocity[axis].load(Ordering::Relaxed))) }
    pub(crate) fn news(&self) -> u32 { self.news.load(Ordering::Relaxed) }
}

/// 펜 움직임을 그대로 전송할 때 한 값이 맡는 시간(초).
pub(crate) const MOTION_STEP: f32 = 0.025;
/// 늦게 몰려온 움직임을 이만큼까지만 쌓아 둔다.
const MOTION_QUEUE: usize = 12;

/// 받은 펜 움직임: 차례를 기다리는 속도들, 지금 속도, 다음 값까지 남은 프레임, 획이 끝났는지.
#[derive(Default)]
struct Guided { waiting: VecDeque<[f32; 2]>, velocity: [f32; 2], left: usize, ended: bool }

/// 속도(약 2mm를 1로 본 초속)와 방향(-1~1)이 소리에 주는 크기, 빠르기, 고음의 양.
fn rubbing(speed: f32, lean: f32) -> (f32, f32, f32) {
    let level = (speed / 25.0).sqrt().clamp(0.16, 1.5) * (speed * 2.0).min(1.0);
    let pitch = (0.84 + 0.28 * (speed / 60.0).min(1.0).sqrt()) * (1.0 + 0.035 * lean);
    let bright = (0.35 + (speed / 50.0).min(1.0).sqrt()) * 10f32.powf(0.15 * lean);
    (level, pitch, bright)
}

/// 펜이 긋는 소리. 녹음에서 손 움직임을 지운 종이 결(paper/)을 잇고, 펜의 속도와 방향으로 크기와 음색을 바꾼다.
/// 다른 사람의 펜은 움직임을 모르므로(무엇을 쓰는지 알 수 없게 보내지 않는다) 속도와 방향을 무작위로 정한다.
/// 그 사람이 그대로 전송하기로 했으면 받은 움직임(`guided`)을 따라간다.
struct Rub {
    owner: i64,
    sounds: &'static [Arc<Decoded>],
    /// 읽는 녹음과, 겹쳐 들어오는 다음 녹음과 그 뒤 지난 프레임.
    current: (usize, Cursor),
    incoming: Option<(usize, Cursor, f32)>,
    rate: f32,
    remaining: usize,
    envelope: f32,
    /// 마지막으로 읽은 소식 번호와 그 뒤 지난 프레임.
    news: (u32, usize),
    /// 다른 사람의 펜: 무작위로 정한 속도와 방향, 다시 꺾기까지 남은 프레임.
    guess: Option<(f32, f32, usize)>,
    guided: Option<Guided>,
    speed: f32,
    lean: f32,
    low: f32,
    random: u32,
}

impl Rub {
    fn new(owner: i64, known: bool, rate: f32, random: u32) -> Self {
        static SOUNDS: OnceLock<Vec<Arc<Decoded>>> = OnceLock::new();
        let sounds = SOUNDS.get_or_init(|| [&include_bytes!("paper/1.wav")[..], include_bytes!("paper/2.wav"), include_bytes!("paper/3.wav")].into_iter().filter_map(|bytes| decode_wav(bytes).ok().map(Arc::new)).collect());
        let first = random as usize / 8 % sounds.len();
        let mut rub = Self { owner, sounds, current: (first, Cursor::new(sounds[first].clone(), 0, rate)), incoming: None, rate, remaining: (HOLD_SECONDS * rate) as usize, envelope: 1.0, news: (0, 0), guess: None, guided: None, speed: 0.0, lean: 0.0, low: 0.0, random: random | 1 };
        if !known {
            // 방향은 정한 데와 다른 데서 시작해 짧은 획에서도 흐르게 한다.
            rub.lean = rub.below(2001) as f32 / 1000.0 - 1.0;
            rub.guess();
            // 서서히 커지면 힘없이 들리므로 처음부터 정한 속도로 시작한다.
            rub.speed = rub.guess.map_or(0.0, |guess| guess.0);
        }
        rub
    }

    fn below(&mut self, n: usize) -> usize {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random as usize % n.max(1)
    }

    /// 속도와 방향을 새로 정하고, 0.2~1초 뒤 아무 때나 다시 꺾는다. 실제로 꺾은 때는 받지 않는다.
    fn guess(&mut self) {
        let [speed, turn, wait] = [(); 3].map(|_| self.below(1001) as f32 / 1000.0);
        // 꺾은 것이 들리도록 지금 방향에서 0.6 넘게 떨어진 곳으로 간다(-1~1을 고리처럼 돈다).
        let lean = (self.lean + 1.0 + 0.6 + 0.8 * turn).rem_euclid(2.0) - 1.0;
        self.guess = Some((36.0 + 24.0 * speed, lean, ((0.2 + 0.8 * wait) * self.rate) as usize));
    }

    /// 지금 따라갈 속도와 방향, 따라가는 데 걸리는 시간(초).
    fn heading(&mut self) -> (f32, f32, [f32; 2]) {
        if let Some(guided) = &mut self.guided {
            if guided.left == 0 && let Some(next) = guided.waiting.pop_front() { (guided.velocity, guided.left) = (next, (MOTION_STEP * self.rate) as usize); }
            guided.left = guided.left.saturating_sub(1);
            let velocity = guided.velocity;
            return self.along(velocity);
        }
        if let Some((speed, lean, left)) = &mut self.guess {
            // 남은 시간으로 나누어 가면 다음에 꺾을 때까지 일정한 빠르기로 바뀐다.
            let heading = (*speed, *lean, [(*left).max(1) as f32 / self.rate; 2]);
            if *left <= 1 { self.guess(); } else { *left -= 1; }
            return heading;
        }
        let news = PEN_MOTION.news();
        self.news = if news == self.news.0 { (news, self.news.1 + 1) } else { (news, 0) };
        // Linux는 펜이 멈추면 소식이 끊긴다.
        let still = self.news.1 as f32 > 0.06 * self.rate;
        self.along(if still { [0.0; 2] } else { PEN_MOTION.get() })
    }

    fn along(&self, [x, y]: [f32; 2]) -> (f32, f32, [f32; 2]) {
        let speed = x.hypot(y);
        // 오른쪽 아래로 그으면 1, 왼쪽 위로 그으면 -1. 거의 멈췄을 때는 방향을 바꾸지 않는다.
        (speed, if speed > 1.0 { (x + y) / speed * std::f32::consts::FRAC_1_SQRT_2 } else { self.lean }, [0.015, 0.04])
    }

    fn next(&mut self) -> Option<(f32, f32)> {
        if self.remaining > 0 { self.remaining -= 1; } else { self.envelope -= 1.0 / (RELEASE_SECONDS * self.rate); }
        if self.envelope <= 0.0 { return None; }
        let (speed, lean, follow) = self.heading();
        self.speed += (speed - self.speed) / (follow[0] * self.rate);
        self.lean += (lean - self.lean) / (follow[1] * self.rate);
        let (level, pitch, bright) = rubbing(self.speed, self.lean);
        let rate = self.rate;
        let read = |cursor: &mut Cursor| { cursor.step = cursor.sound.rate as f64 / rate as f64 * pitch as f64; cursor.next().unwrap_or_default().0 };
        let (fade, mut value) = (0.1 * rate, read(&mut self.current.1));
        if let Some((_, cursor, passed)) = &mut self.incoming {
            let (into, out) = ((*passed / fade).min(1.0) * std::f32::consts::FRAC_PI_2).sin_cos();
            value = value * out + read(cursor) * into;
            *passed += 1.0;
        } else if (self.current.1.sound.frames() as f64 - self.current.1.position) / self.current.1.step <= fade as f64 * 1.4 {
            // 방금 쓴 녹음은 피하고, 앞쪽 아무 데서나 시작해 끝까지 읽는다.
            let pick = (self.current.0 + 1 + self.below(self.sounds.len() - 1)) % self.sounds.len();
            let sound = self.sounds[pick].clone();
            let start = sound.rate as usize / 10 + self.below(sound.frames() / 4);
            self.incoming = Some((pick, Cursor::new(sound, start, rate), 0.0));
        }
        if let Some((pick, cursor, _)) = self.incoming.take_if(|next| next.2 >= fade) { self.current = (pick, cursor); }
        self.low += (value - self.low) * (1.0 - (-std::f32::consts::TAU * 2500.0 / rate).exp());
        let value = (self.low + (value - self.low) * bright) * level * self.envelope;
        Some((value, value))
    }
}

enum Source { Once(Cursor), Rub(Rub) }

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

    /// `owner`의 긋는 소리. `known`이면 이 컴퓨터의 펜 움직임을 따라가고, 아니면 무작위로 바뀐다.
    pub fn rubbed(owner: i64, known: bool, device_rate: u32, gain: f32, placement: Placement, random: u32) -> Self {
        Self::with_source(Source::Rub(Rub::new(owner, known, device_rate.max(1) as f32, random)), device_rate, gain, placement)
    }

    fn with_source(source: Source, device_rate: u32, gain: f32, placement: Placement) -> Self {
        let eq = placement.eq.then(|| SpatialEq::new(placement.azimuth, placement.depth, placement.spread, device_rate.max(1) as f32));
        Self { source, gain, left: placement.left.clamp(0.0, 1.0), right: placement.right.clamp(0.0, 1.0), tail: if placement.eq { (device_rate as f32 * 0.12) as usize } else { 0 }, eq }
    }

    /// `owner`의 이어지는 소리를 더 유지한다. 그런 소리가 없거나 이미 줄어들고 있으면 false.
    pub fn extend(&mut self, owner: i64) -> bool {
        let Source::Rub(rub) = &mut self.source else { return false };
        if rub.owner != owner || rub.remaining == 0 || rub.guided.as_ref().is_some_and(|guided| guided.ended) { return false; }
        rub.remaining = (HOLD_SECONDS * rub.rate) as usize;
        true
    }

    /// `owner`의 이어지는 소리를 부드럽게 끝낸다.
    pub fn release(&mut self, owner: i64) {
        if let Source::Rub(rub) = &mut self.source && rub.owner == owner {
            // 받아 둔 움직임이 남았으면 마저 들려주고 끝낸다.
            rub.remaining = rub.guided.as_mut().map_or(0, |guided| { guided.ended = true; guided.left + guided.waiting.len() * (MOTION_STEP * rub.rate) as usize });
        }
    }

    /// `owner`의 긋는 소리에 받은 펜 움직임을 이어 준다. 그런 소리가 없으면 false.
    pub fn guide(&mut self, owner: i64, velocities: &[[f32; 2]]) -> bool {
        let Source::Rub(rub) = &mut self.source else { return false };
        if rub.owner != owner || rub.remaining == 0 || rub.guided.as_ref().is_some_and(|guided| guided.ended) { return false; }
        let guided = rub.guided.get_or_insert_default();
        guided.waiting.extend(velocities);
        let late = guided.waiting.len().saturating_sub(MOTION_QUEUE);
        guided.waiting.drain(..late);
        true
    }

    fn next_frame(&mut self) -> Option<(f32, f32, f32)> {
        let frame = match &mut self.source { Source::Once(cursor) => cursor.next(), Source::Rub(rub) => rub.next() };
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
    fn someone_elses_pen_turns_at_random_times() {
        // 0.3초마다 신호가 6초 동안 올 때, 0.01초마다의 방향과 꺾은 때
        let stroke = |random| {
            let mut voice = Voice::rubbed(2, false, 48000, 1.0, Placement::default(), random);
            let (mut leans, mut turns, mut target) = (Vec::new(), Vec::new(), None);
            for tick in 0..600 {
                if tick % 30 == 29 { assert!(voice.extend(2)); }
                for _ in 0..480 { assert!(voice.next_frame().is_some()); }
                let Source::Rub(rub) = &voice.source else { panic!() };
                leans.push(rub.lean);
                let next = rub.guess.map(|guess| guess.1);
                if target.replace(next).is_some_and(|before| before != next) { turns.push(tick); }
            }
            (leans, turns)
        };
        assert_ne!(stroke(7).1, stroke(123456).1);
        for random in [7, 99, 5555, 123456] {
            let (leans, turns) = stroke(random);
            assert!((6..=20).contains(&turns.len()), "{turns:?}");
            assert!(turns.windows(2).all(|pair| (19..=102).contains(&(pair[1] - pair[0]))), "{turns:?}");
            assert!(turns.iter().any(|tick| tick % 30 != 29), "신호가 온 때와 상관없이 꺾는다: {turns:?}");
            // 다음에 꺾을 때까지 일정한 빠르기로 바뀐다.
            assert!(leans.iter().all(|lean| lean.abs() <= 1.001) && leans.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.08), "{leans:?}");
            for pair in turns.windows(2) {
                let steps: Vec<f32> = leans[pair[0] + 1..pair[1] - 1].windows(2).map(|pair| pair[1] - pair[0]).collect();
                assert!(steps.iter().all(|step| (step - steps[0]).abs() < 0.002), "{steps:?}");
            }
        }
    }

    #[test]
    fn someone_elses_short_stroke_is_as_strong_as_mine() {
        let loudness = |known| {
            let mut voice = Voice::rubbed(2, known, 48000, 1.0, Placement::default(), 7);
            let sum: f32 = (0..7200).map(|_| { if known { PEN_MOTION.set([40.0, 30.0]); } voice.next_frame().unwrap().0.powi(2) }).sum();
            10.0 * (sum / 7200.0).log10()
        };
        let (mine, theirs) = (loudness(true), loudness(false));
        assert!((mine - theirs).abs() < 3.0, "{mine} {theirs}");
    }

    #[test]
    fn a_shared_pen_follows_its_motion_to_the_end() {
        let mut voice = Voice::rubbed(2, false, 48000, 1.0, Placement::default(), 7);
        let lean = |voice: &Voice| { let Source::Rub(rub) = &voice.source else { panic!() }; rub.lean };
        assert!(!voice.guide(3, &[[30.0, 30.0]]), "다른 사람의 움직임");
        // 오른쪽 아래로 0.1초, 이어서 왼쪽 위로 0.2초
        assert!(voice.guide(2, &[[30.0, 30.0]; 4]));
        for _ in 0..4800 { voice.next_frame(); }
        assert!(lean(&voice) > 0.8, "{}", lean(&voice));
        assert!(voice.guide(2, &[[-30.0, -30.0]; 8]));
        voice.release(2);
        assert!(!voice.extend(2) && !voice.guide(2, &[[1.0, 1.0]]), "끝난 획은 다음 획과 잇지 않는다");
        for _ in 0..9500 { assert!(voice.next_frame().is_some()); }
        assert!(lean(&voice) < -0.8, "{}", lean(&voice));
        assert!((0..7000).any(|_| voice.next_frame().is_none()));
    }

    #[test]
    fn a_rubbed_sound_ends_without_news() {
        let mut voices = vec![Voice::rubbed(1, false, 48000, 1.0, Placement::default(), 7)];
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
