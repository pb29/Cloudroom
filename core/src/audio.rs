use crate::mixer::{decode_wav, mix_frame_wet, Decoded, Placement, Reverb, Voice};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
};
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc, Mutex,
    },
    time::Duration,
};

const MAX_VOICES: usize = 48;

#[derive(Serialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

enum Command {
    SetDevice(Option<String>, mpsc::Sender<bool>),
}

pub struct AudioEngine {
    voices: Arc<Mutex<Vec<Voice>>>,
    rate: Arc<AtomicU32>,
    ready: Arc<AtomicBool>,
    commands: Mutex<mpsc::Sender<Command>>,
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
    names.into_iter().map(|name| DeviceInfo { id: name.clone(), name }).collect()
}

fn find_device(wanted: &Option<String>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if let Some(name) = wanted
        && let Ok(mut devices) = host.output_devices()
            && let Some(device) = devices.find(|device| device.name().ok().as_deref() == Some(name.as_str())) {
                return Some(device);
            }
    host.default_output_device()
}

fn build_stream<T>(device: &cpal::Device, config: &StreamConfig, voices: Arc<Mutex<Vec<Voice>>>) -> Result<Stream, String>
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
            |error| crate::diagnostic_log(format!("audio stream error: {error}")),
            None,
        )
        .map_err(|e| e.to_string())
}

fn open_stream(wanted: &Option<String>, voices: &Arc<Mutex<Vec<Voice>>>, rate: &Arc<AtomicU32>) -> Result<(Stream, String), String> {
    let device = find_device(wanted).ok_or_else(|| "no_output_device".to_owned())?;
    let name = device.name().unwrap_or_default();
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    if let Ok(mut active) = voices.lock() {
        active.clear();
    }
    rate.store(config.sample_rate.0, Ordering::Relaxed);
    let stream = match format {
        SampleFormat::F32 => build_stream::<f32>(&device, &config, voices.clone())?,
        SampleFormat::I16 => build_stream::<i16>(&device, &config, voices.clone())?,
        SampleFormat::U16 => build_stream::<u16>(&device, &config, voices.clone())?,
        SampleFormat::I32 => build_stream::<i32>(&device, &config, voices.clone())?,
        _ => return Err("unsupported_sample_format".into()),
    };
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name))
}

fn audio_thread(receiver: mpsc::Receiver<Command>, voices: Arc<Mutex<Vec<Voice>>>, rate: Arc<AtomicU32>, ready: Arc<AtomicBool>) {
    let mut wanted: Option<String> = None;
    let mut stream: Option<(Stream, String)> = None;
    let open = |wanted: &Option<String>, stream: &mut Option<(Stream, String)>| {
        *stream = None;
        match open_stream(wanted, &voices, &rate) {
            Ok(opened) => {
                crate::diagnostic_log(format!("audio output opened: {}", opened.1));
                *stream = Some(opened);
                ready.store(true, Ordering::Relaxed);
            }
            Err(error) => {
                crate::diagnostic_log(format!("audio output failed: {error}"));
                ready.store(false, Ordering::Relaxed);
            }
        }
    };
    loop {
        match receiver.recv_timeout(Duration::from_secs(2)) {
            Ok(Command::SetDevice(name, reply)) => {
                wanted = name;
                open(&wanted, &mut stream);
                let _ = reply.send(stream.is_some());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let reopen = if stream.is_none() {
                    true
                } else if wanted.is_none() {
                    let current = cpal::default_host().default_output_device().and_then(|device| device.name().ok());
                    match (&stream, current) {
                        (Some((_, opened)), Some(current)) => *opened != current,
                        _ => false,
                    }
                } else {
                    false
                };
                if reopen {
                    open(&wanted, &mut stream);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

impl AudioEngine {
    pub fn new() -> Self {
        let voices = Arc::new(Mutex::new(Vec::new()));
        let rate = Arc::new(AtomicU32::new(48000));
        let ready = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel();
        let thread_voices = voices.clone();
        let thread_rate = rate.clone();
        let thread_ready = ready.clone();
        std::thread::Builder::new()
            .name("cloudroom-audio".into())
            .spawn(move || audio_thread(receiver, thread_voices, thread_rate, thread_ready))
            .ok();
        Self { voices, rate, ready, commands: Mutex::new(sender), cache: Mutex::new(HashMap::new()) }
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Relaxed)
    }

    pub fn set_device(&self, name: Option<String>) -> bool {
        let (reply, answer) = mpsc::channel();
        let sent = self.commands.lock().map(|sender| sender.send(Command::SetDevice(name, reply)).is_ok()).unwrap_or(false);
        if !sent {
            return false;
        }
        answer.recv_timeout(Duration::from_secs(10)).unwrap_or(false)
    }

    pub fn play(&self, key: &str, gain: f32, placement: Placement, load: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<(), String> {
        if !self.ready.load(Ordering::Relaxed) {
            return Err("audio_unavailable".into());
        }
        let cached = self.cache.lock().map_err(|_| "cache_poisoned".to_owned())?.get(key).cloned();
        let sound = match cached {
            Some(sound) => sound,
            None => {
                let decoded = Arc::new(decode_wav(&load()?)?);
                self.cache.lock().map_err(|_| "cache_poisoned".to_owned())?.insert(key.to_owned(), decoded.clone());
                decoded
            }
        };
        let voice = Voice::new(sound, self.rate.load(Ordering::Relaxed), gain.clamp(0.0, 1.0), placement);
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
