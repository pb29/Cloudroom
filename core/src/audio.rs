use crate::mixer::{decode_wav, mix_frame_wet, Decoded, Placement, Reverb, Voice};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
};
use std::{
    collections::HashMap,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

const MAX_VOICES: usize = 48;
/// 장치가 바뀌거나 끊긴 직후에는 새 장치가 아직 열리지 않을 수 있다. 그때만 이 간격으로 정해진 번수까지 다시 열어 본다.
const RETRY_DELAY: Duration = Duration::from_millis(500);
const RETRIES: u32 = 20;
/// 이만큼 멀쩡했던 스트림이 끊기면 다시 여는 번수를 새로 센다. 열자마자 끊기는 장치를 끝없이 다시 열지 않는다.
const STEADY: Duration = Duration::from_secs(10);

pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

/// 소리 스레드를 깨우는 일. 이것이 오지 않으면 스레드는 잠들어 있다.
pub(crate) enum Wake {
    /// 낼 장치를 우선하는 순서로 정한다. 맨 앞 장치로 열렸는지 돌려준다.
    Select(Vec<String>, mpsc::Sender<bool>),
    /// 시스템의 기본 출력 장치나 장치 목록이 바뀌었다.
    DevicesChanged,
    /// 스트림이 오류로 끊겼다.
    StreamFailed,
    /// 소리 서버(PipeWire)가 끝났다. 스트림은 오류 없이 멈춰 있다.
    #[cfg(target_os = "linux")]
    ServerLost,
}

pub struct AudioEngine {
    voices: Arc<Mutex<Vec<Voice>>>,
    rate: Arc<AtomicU32>,
    ready: Arc<AtomicBool>,
    commands: Mutex<mpsc::Sender<Wake>>,
    cache: Mutex<HashMap<String, Arc<Decoded>>>,
}

pub fn list_devices() -> Vec<DeviceInfo> {
    let host = cpal::default_host();
    let mut names: Vec<String> = Vec::new();
    if let Ok(devices) = host.output_devices() {
        for device in devices {
            if let Ok(name) = device.name()
                && !names.contains(&name) {
                    names.push(name);
                }
        }
    }
    names.into_iter().filter_map(|id| Some(DeviceInfo { name: label(&id)?, id })).collect()
}

/// 목록에 보일 이름. ALSA는 카드 하나를 여러 이름으로 내놓으므로 Linux에서는 카드마다 하나만 카드 이름으로 보인다.
#[cfg(target_os = "linux")]
fn label(id: &str) -> Option<String> {
    let card = id.strip_prefix("sysdefault:CARD=")?;
    // " 0 [Generic        ]: HDA-Intel - HD-Audio Generic"
    let cards = std::fs::read_to_string("/proc/asound/cards").unwrap_or_default();
    let name = cards.lines().find_map(|line| {
        let (found, rest) = line.split_once('[')?.1.split_once(']')?;
        (found.trim() == card).then(|| rest.split_once(" - ").map(|(_, name)| name.trim().to_owned()))?
    });
    Some(name.unwrap_or_else(|| card.to_owned()))
}

#[cfg(not(target_os = "linux"))]
fn label(id: &str) -> Option<String> {
    Some(id.to_owned())
}

/// 있는 장치만 우선하는 순서로 고른다. 맨 앞 장치인지를 함께 돌려준다.
fn in_order<T>(order: &[String], mut present: Vec<(String, T)>) -> Vec<(T, bool)> {
    let mut take = |name: &String| present.iter().position(|(found, _)| found == name).map(|at| present.swap_remove(at).1);
    order.iter().enumerate().filter_map(|(rank, name)| Some((take(name)?, rank == 0))).collect()
}

/// 지금 열어 볼 장치들. 고른 장치가 모두 없으면 기본 출력 장치만 남는다. 고르지 않았으면 기본 장치가 맨 앞 장치다.
fn candidates(order: &[String]) -> Vec<(cpal::Device, bool)> {
    let host = cpal::default_host();
    let present = if order.is_empty() { None } else { host.output_devices().ok() };
    let present = present.into_iter().flatten().filter_map(|device| Some((device.name().ok()?, device))).collect();
    let mut found = in_order(order, present);
    found.extend(host.default_output_device().map(|device| (device, order.is_empty())));
    found
}

/// 같은 장치인지. Windows는 이름이 같은 장치가 여럿일 수 있어 장치 ID로 비교한다.
#[cfg(windows)]
fn same_device(a: &cpal::Device, b: &cpal::Device) -> bool {
    use cpal::platform::DeviceInner::Wasapi;
    let (Wasapi(a), Wasapi(b)) = (a.as_inner(), b.as_inner());
    a == b
}

#[cfg(not(windows))]
fn same_device(a: &cpal::Device, b: &cpal::Device) -> bool {
    a.name().ok() == b.name().ok()
}

fn build_stream<T>(device: &cpal::Device, config: &StreamConfig, voices: Arc<Mutex<Vec<Voice>>>, failed: Arc<AtomicBool>, wake: mpsc::Sender<Wake>) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let mut reverb = Reverb::new(config.sample_rate.0);
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                let Ok(mut active) = voices.lock() else {
                    for sample in data.iter_mut() {
                        *sample = T::EQUILIBRIUM;
                    }
                    return;
                };
                for frame in data.chunks_mut(channels.max(1)) {
                    let (dry_left, dry_right, wet) = mix_frame_wet(&mut active);
                    let (tail_left, tail_right) = reverb.process(wet);
                    let left = (dry_left + tail_left).clamp(-1.0, 1.0);
                    let right = (dry_right + tail_right).clamp(-1.0, 1.0);
                    if frame.len() == 1 {
                        frame[0] = T::from_sample((left + right) * 0.5);
                    } else {
                        frame[0] = T::from_sample(left);
                        frame[1] = T::from_sample(right);
                        for extra in frame.iter_mut().skip(2) {
                            *extra = T::EQUILIBRIUM;
                        }
                    }
                }
            },
            move |error| {
                crate::diagnostic_log(format!("audio stream error: {error}"));
                failed.store(true, Ordering::Relaxed);
                let _ = wake.send(Wake::StreamFailed);
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// 열려 있는 출력.
struct Opened {
    /// 들고 있는 동안만 소리가 난다.
    _stream: Stream,
    device: cpal::Device,
    /// 끊겼는지. 스트림마다 새로 만들어, 닫힌 스트림의 늦은 오류가 새 스트림에 섞이지 않는다.
    failed: Arc<AtomicBool>,
    since: Instant,
}

/// 소리 스레드가 들고 있는 출력 상태.
struct Output {
    order: Vec<String>,
    opened: Option<Opened>,
    last_error: String,
    voices: Arc<Mutex<Vec<Voice>>>,
    rate: Arc<AtomicU32>,
    ready: Arc<AtomicBool>,
    wake: mpsc::Sender<Wake>,
}

/// 낼 장치를 맞춘 결과.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Settled {
    /// 맨 앞 장치로 낸다.
    First,
    /// 맨 앞 장치가 없어 있는 것 중 가장 앞선 장치로 낸다. 낼 장치가 하나도 없을 때도 여기다. 다음 이벤트까지 할 일이 없다.
    Instead,
    /// 있는데 열리지 않는 장치가 있다. 잠시 뒤 다시 해 본다.
    Failed,
}

impl Output {
    fn new(voices: Arc<Mutex<Vec<Voice>>>, rate: Arc<AtomicU32>, ready: Arc<AtomicBool>, wake: mpsc::Sender<Wake>) -> Self {
        Self { order: Vec::new(), opened: None, last_error: String::new(), voices, rate, ready, wake }
    }

    /// 새 장치로 바꿔 연다. 열리지 않으면 내던 장치를 그대로 둔다.
    fn open(&mut self, device: cpal::Device) -> Result<(), String> {
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let failed = Arc::new(AtomicBool::new(false));
        let (voices, flag, wake) = (self.voices.clone(), failed.clone(), self.wake.clone());
        let stream = match format {
            SampleFormat::F32 => build_stream::<f32>(&device, &config, voices, flag, wake)?,
            SampleFormat::I16 => build_stream::<i16>(&device, &config, voices, flag, wake)?,
            SampleFormat::U16 => build_stream::<u16>(&device, &config, voices, flag, wake)?,
            SampleFormat::I32 => build_stream::<i32>(&device, &config, voices, flag, wake)?,
            _ => return Err("unsupported_sample_format".into()),
        };
        self.close();
        if let Ok(mut active) = self.voices.lock() {
            active.clear();
        }
        self.rate.store(config.sample_rate.0, Ordering::Relaxed);
        stream.play().map_err(|e| e.to_string())?;
        crate::diagnostic_log(format!("audio output opened: {}", device.name().unwrap_or_default()));
        self.opened = Some(Opened { _stream: stream, device, failed, since: Instant::now() });
        self.ready.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn close(&mut self) {
        self.ready.store(false, Ordering::Relaxed);
        self.opened = None;
    }

    /// 있는 장치 중 가장 앞선 것으로 낸다. 이미 그 장치로 내고 있으면 그대로 둔다.
    fn settle(&mut self) -> Settled {
        let mut result = None;
        for (device, first) in candidates(&self.order) {
            let playing = self.opened.as_ref().is_some_and(|o| !o.failed.load(Ordering::Relaxed) && same_device(&o.device, &device));
            match if playing { Ok(()) } else { self.open(device) } {
                Ok(()) => {
                    self.last_error.clear();
                    return result.unwrap_or(if first { Settled::First } else { Settled::Instead });
                }
                Err(error) => {
                    // 다시 열어 보는 동안 같은 오류는 한 번만 적는다.
                    if self.last_error != error {
                        crate::diagnostic_log(format!("audio output failed: {error}"));
                        self.last_error = error;
                    }
                    result = Some(Settled::Failed);
                }
            }
        }
        self.close();
        result.unwrap_or(Settled::Instead)
    }

    /// 장치가 막 사라진 순간에는 cpal이 패닉할 수 있다. 소리 스레드가 죽지 않게 막고, 잠시 뒤 다시 한다.
    fn guarded(&mut self, action: impl FnOnce(&mut Self) -> Settled) -> Settled {
        catch_unwind(AssertUnwindSafe(|| action(self))).unwrap_or_else(|_| {
            crate::diagnostic_log("audio output panicked");
            let _ = catch_unwind(AssertUnwindSafe(|| self.close()));
            Settled::Failed
        })
    }

    /// 내던 스트림이 끊겼으면 닫고, 그 스트림이 얼마나 오래 났는지 돌려준다. 이미 바꾼 스트림의 늦은 오류면 None.
    fn drop_failed(&mut self) -> Option<Duration> {
        let lived = self.opened.as_ref().filter(|o| o.failed.load(Ordering::Relaxed))?.since.elapsed();
        self.close();
        Some(lived)
    }
}

/// 할 일이 올 때만 깨어난다. 장치를 여는 데 실패한 직후에만 잠깐 시간을 재며 다시 해 본다.
fn audio_thread(receiver: mpsc::Receiver<Wake>, mut output: Output) {
    let _watch = crate::audio_events::watch(output.wake.clone());
    let mut retries = 0;
    let mut waiting = false;
    loop {
        let wake = if waiting { receiver.recv_timeout(RETRY_DELAY) } else { receiver.recv().map_err(Into::into) };
        let settled = match wake {
            Ok(Wake::Select(order, reply)) => {
                (output.order, retries) = (order, RETRIES);
                let settled = output.guarded(Output::settle);
                let _ = reply.send(settled == Settled::First);
                settled
            }
            Ok(Wake::DevicesChanged) => {
                retries = RETRIES;
                output.guarded(Output::settle)
            }
            Ok(Wake::StreamFailed) => {
                let Some(lived) = output.drop_failed() else { continue };
                if lived >= STEADY {
                    retries = RETRIES;
                }
                Settled::Failed
            }
            #[cfg(target_os = "linux")]
            Ok(Wake::ServerLost) => {
                output.close();
                retries = RETRIES;
                Settled::Failed
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                retries -= 1;
                output.guarded(Output::settle)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        waiting = settled == Settled::Failed && retries > 0;
    }
}

impl AudioEngine {
    pub fn new() -> Self {
        let voices = Arc::new(Mutex::new(Vec::new()));
        let rate = Arc::new(AtomicU32::new(48000));
        let ready = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel();
        // 스트림은 스레드를 옮겨 다닐 수 없어서 출력 상태는 소리 스레드 안에서 만든다.
        let shared = (voices.clone(), rate.clone(), ready.clone(), sender.clone());
        std::thread::Builder::new().name("cloudroom-audio".into()).spawn(move || audio_thread(receiver, Output::new(shared.0, shared.1, shared.2, shared.3))).ok();
        Self { voices, rate, ready, commands: Mutex::new(sender), cache: Mutex::new(HashMap::new()) }
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Relaxed)
    }

    /// 낼 장치를 우선하는 순서로 정한다. 비었으면 기본 출력 장치를 따라간다. 맨 앞 장치로 열렸으면 true.
    pub fn set_device(&self, order: Vec<String>) -> bool {
        let (reply, answer) = mpsc::channel();
        let sent = self.commands.lock().map(|sender| sender.send(Wake::Select(order, reply)).is_ok()).unwrap_or(false);
        if !sent {
            return false;
        }
        answer.recv_timeout(Duration::from_secs(10)).unwrap_or(false)
    }

    fn sound(&self, key: &str, load: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Arc<Decoded>, String> {
        if let Some(sound) = self.cache.lock().map_err(|_| "cache_poisoned".to_owned())?.get(key) { return Ok(sound.clone()); }
        let decoded = Arc::new(decode_wav(&load()?)?);
        self.cache.lock().map_err(|_| "cache_poisoned".to_owned())?.insert(key.to_owned(), decoded.clone());
        Ok(decoded)
    }

    pub fn play(&self, key: &str, gain: f32, placement: Placement, load: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<(), String> {
        if !self.is_ready() {
            return Err("audio_unavailable".into());
        }
        let sound = self.sound(key, load)?;
        self.start(Voice::new(sound, self.rate.load(Ordering::Relaxed), gain.clamp(0.0, 1.0), placement))
    }

    /// `owner`가 긋는 동안 이어지는 소리를 시작한다.
    pub fn hold(&self, owner: i64, gain: f32, placement: Placement) -> Result<(), String> {
        if !self.is_ready() {
            return Err("audio_unavailable".into());
        }
        let random = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos());
        let (rate, gain) = (self.rate.load(Ordering::Relaxed), gain.clamp(0.0, 1.0));
        let known = owner == -1 && (!crate::soundcore::heard_by_others() || crate::soundcore::shares_pen_motion());
        self.start(Voice::rubbed(owner, known, rate, gain, placement, random))
    }

    /// `owner`의 이어지는 소리를 더 유지한다. 그런 소리가 없으면 false.
    pub fn extend(&self, owner: i64) -> bool {
        self.voices.lock().is_ok_and(|mut active| active.iter_mut().any(|voice| voice.extend(owner)))
    }

    /// `owner`의 긋는 소리에 받은 펜 움직임을 이어 준다.
    pub fn guide(&self, owner: i64, velocities: &[[f32; 2]]) {
        if let Ok(mut active) = self.voices.lock() { active.iter_mut().any(|voice| voice.guide(owner, velocities)); }
    }

    /// `owner`의 이어지는 소리를 부드럽게 끝낸다.
    pub fn release(&self, owner: i64) {
        if let Ok(mut active) = self.voices.lock() { active.iter_mut().for_each(|voice| voice.release(owner)); }
    }

    fn start(&self, voice: Voice) -> Result<(), String> {
        let mut active = self.voices.lock().map_err(|_| "voices_poisoned".to_owned())?;
        if active.len() >= MAX_VOICES {
            active.remove(0);
        }
        active.push(voice);
        Ok(())
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output() -> (Output, mpsc::Receiver<Wake>) {
        let (wake, woken) = mpsc::channel();
        (Output::new(Arc::default(), Arc::default(), Arc::default(), wake), woken)
    }

    #[test]
    fn the_most_recent_present_choice_wins() {
        let order = ["헤드폰", "모니터", "스피커"].map(String::from);
        let pick = |present: &[&str]| in_order(&order, present.iter().map(|name| (name.to_string(), name.to_string())).collect());
        let picked = |name: &str, first| (name.to_owned(), first);
        assert_eq!(pick(&["스피커", "모니터", "헤드폰"])[0], picked("헤드폰", true));
        assert_eq!(pick(&["스피커", "모니터"]), [picked("모니터", false), picked("스피커", false)], "빠지면 그전에 고른 장치");
        assert!(pick(&["고른 적 없는 장치"]).is_empty(), "모두 없으면 기본 출력 장치만 남는다");
        assert_eq!(pick(&["헤드폰", "스피커"])[0], picked("헤드폰", true), "돌아오면 되돌아간다");
    }

    #[test]
    fn a_panic_does_not_kill_the_output() {
        let (mut output, _woken) = output();
        output.ready.store(true, Ordering::Relaxed);
        assert_eq!(output.guarded(|_| panic!("장치가 사라졌다")), Settled::Failed, "잠시 뒤 다시 한다");
        assert!(!output.ready.load(Ordering::Relaxed), "열려 있지 않다고 알린다");
    }

    /// 실제 출력 장치가 있어야 한다. 소리는 내지 않는다. `cargo test -p cloudroom-core audio -- --ignored`
    #[test]
    #[ignore]
    fn follows_the_chosen_order_and_reopens_after_errors() {
        let (mut output, _woken) = output();
        assert_eq!(output.settle(), Settled::First, "기본 장치로 열린다");
        let since = output.opened.as_ref().unwrap().since;
        assert_eq!(output.settle(), Settled::First);
        assert_eq!(output.opened.as_ref().unwrap().since, since, "같은 장치면 다시 열지 않는다");

        assert!(output.drop_failed().is_none());
        output.opened.as_ref().unwrap().failed.store(true, Ordering::Relaxed);
        assert!(output.drop_failed().is_some() && output.opened.is_none(), "오류가 나면 닫는다");
        assert_eq!(output.settle(), Settled::First, "다시 연다");

        let device = output.opened.as_ref().unwrap().device.name().unwrap();
        output.order = vec!["없는 장치".to_owned(), device.clone()];
        assert_eq!(output.settle(), Settled::Instead, "없는 장치 대신 그전에 고른 장치로 낸다");
        assert_eq!(output.opened.as_ref().unwrap().device.name().unwrap(), device);
        output.order = vec!["없는 장치".to_owned()];
        assert_eq!(output.settle(), Settled::Instead, "고른 장치가 모두 없으면 기본 장치로 낸다");
        assert!(output.ready.load(Ordering::Relaxed));
    }
}
