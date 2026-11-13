// 설치 프로그램 파일의 구조: [설치 프로그램 본체][압축한 앱][메타 JSON][메타 길이 u32][매직 8바이트]
// 설치 프로그램은 자기 파일의 끝에서 압축한 앱을 찾는다. 제거 프로그램은 앱이 빠진 본체만 복사해 만든다.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

const MAGIC: &[u8; 8] = b"CRSETUP1";

#[derive(Deserialize, Clone)]
pub struct Meta {
    pub version: String,
    pub raw_len: u64,
    pub sha256: String,
    pub payload_len: u64,
    /// 압축한 파일이 무엇인지. 비어 있으면 앱 실행 파일 자체(옛 방식), "velopack"이면 Velopack의 Setup.exe이다.
    #[serde(default)]
    pub kind: String,
}

pub struct Payload {
    pub meta: Meta,
    /// 압축한 앱이 시작하는 위치. 앞부분(0..offset)이 설치 프로그램 본체이다.
    pub offset: u64,
}

pub fn locate(exe: &Path) -> Option<Payload> {
    let mut file = File::open(exe).ok()?;
    let total = file.metadata().ok()?.len();
    if total < 12 {
        return None;
    }
    file.seek(SeekFrom::Start(total - 12)).ok()?;
    let mut tail = [0u8; 12];
    file.read_exact(&mut tail).ok()?;
    if &tail[4..] != MAGIC {
        return None;
    }
    let json_len = u32::from_le_bytes(tail[..4].try_into().ok()?) as u64;
    let json_start = total.checked_sub(12 + json_len)?;
    file.seek(SeekFrom::Start(json_start)).ok()?;
    let mut json = vec![0u8; json_len as usize];
    file.read_exact(&mut json).ok()?;
    let meta: Meta = serde_json::from_slice(&json).ok()?;
    let offset = json_start.checked_sub(meta.payload_len)?;
    Some(Payload { meta, offset })
}

/// 설치 프로그램 본체(앱이 빠진 부분). 설치 폴더에 제거 프로그램으로 복사한다.
pub fn stub_bytes(exe: &Path, payload: &Payload) -> Result<Vec<u8>, String> {
    let mut file = File::open(exe).map_err(|e| e.to_string())?;
    let mut bytes = vec![0u8; payload.offset as usize];
    file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// 압축한 앱을 풀어 `dest`에 쓴다. 진행률(0.0~1.0)을 알리고, 끝나면 sha256을 확인한다.
pub fn extract(exe: &Path, payload: &Payload, dest: &Path, progress: &mut dyn FnMut(f32)) -> Result<(), String> {
    let mut file = File::open(exe).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(payload.offset)).map_err(|e| e.to_string())?;
    let mut decoder = brotli_decompressor::Decompressor::new(file.take(payload.meta.payload_len), 256 * 1024);
    let mut out = File::create(dest).map_err(|e| format!("create_failed: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut written = 0u64;
    loop {
        let read = decoder.read(&mut buffer).map_err(|e| format!("decompress_failed: {e}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read]).map_err(|e| format!("write_failed: {e}"))?;
        written += read as u64;
        progress((written as f32 / payload.meta.raw_len.max(1) as f32).min(1.0));
    }
    out.flush().map_err(|e| e.to_string())?;
    drop(out);
    let digest = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    if written != payload.meta.raw_len || !digest.eq_ignore_ascii_case(&payload.meta.sha256) {
        return Err("payload_corrupted".into());
    }
    Ok(())
}
