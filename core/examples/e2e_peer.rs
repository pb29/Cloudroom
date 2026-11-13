//! e2e_session의 상대역: 코드 파일이 생기면 그 구름에 들어가 입력을 계속 보내고, 떠나라는 파일이 생기면 나간다.
//! 실행: cargo run -p cloudroom-core --example e2e_peer <서버 주소> <저장폴더> [--random] [--chat <밀리초>]
//! `--random`을 주면 코드 파일을 기다리지 않고 공개된 구름에 무작위로 들어간다. (구름이 공개 상태여야 한다)
//! `--chat`을 주면 그 간격마다 채팅도 보낸다. (구름에서 채팅이 켜져 있어야 한다. 서버가 짧은 시간의 연속 전송을 막으므로 2000 이상을 권한다)
//! <저장폴더>/code.txt를 기다렸다가 들어가고, <저장폴더>/peer-leave.txt가 생기거나 두 분이 지나면 나간다.
use futures_util::{SinkExt, StreamExt};
use std::{path::PathBuf, time::{Duration, Instant}};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::header::SEC_WEBSOCKET_PROTOCOL, Message};

#[tokio::main]
async fn main() {
    cloudroom_core::install_crypto_provider();
    let server = std::env::args().nth(1).expect("서버 주소");
    let dir: PathBuf = std::env::args().nth(2).expect("저장 폴더").into();
    assert!(server.starts_with("http://localhost") || server.starts_with("http://127.0.0.1"), "로컬 서버가 아니다: {server}");
    let args: Vec<String> = std::env::args().collect();
    let chat_every: Option<Duration> = args.iter().position(|a| a == "--chat").and_then(|at| args.get(at + 1)).and_then(|v| v.parse().ok()).map(Duration::from_millis);
    let (code_file, leave_file) = (dir.join("code.txt"), dir.join("peer-leave.txt"));
    let _ = std::fs::remove_file(&leave_file);
    let random = args.iter().any(|a| a == "--random");
    let started = Instant::now();
    let code = if random { String::new() } else { loop {
        if let Ok(code) = std::fs::read_to_string(&code_file) && code.trim().len() == 6 {
            break code.trim().to_owned();
        }
        assert!(started.elapsed() < Duration::from_secs(120), "code.txt가 생기지 않음");
        tokio::time::sleep(Duration::from_millis(200)).await;
    } };
    let address = format!("{}/ws?nick=Peer", server.trim_end_matches('/').replacen("http:", "ws:", 1));
    let mut request = address.into_client_request().expect("request");
    request.headers_mut().insert(SEC_WEBSOCKET_PROTOCOL, "cloudroom-v1".parse().unwrap());
    let (stream, _) = tokio_tungstenite::connect_async(request).await.expect("connect");
    let (mut writer, mut reader) = stream.split();
    let text = |value: serde_json::Value| Message::Text(value.to_string().into());
    writer.send(text(serde_json::json!({ "t": "sounds", "key": "plastic", "mouse": "plastic", "pen": "paper", "emoji": "1f98a" }))).await.expect("sounds");
    let join = if random { serde_json::json!({ "t": "join_random" }) } else { serde_json::json!({ "t": "join", "code": code }) };
    writer.send(text(join)).await.expect("join");
    println!("peer: joined {code}");
    // 받은 메시지는 읽기만 하고 버린다. 읽지 않으면 서버가 연결을 끊는다.
    tokio::spawn(async move { while let Some(Ok(_)) = reader.next().await {} });
    // 글자 키(16)를 0.15초마다 누른 것처럼 보낸다.
    let mut last_chat = Instant::now();
    let mut sent_chats = 0u32;
    while !leave_file.exists() && started.elapsed() < Duration::from_secs(120) {
        if let Some(every) = chat_every && last_chat.elapsed() >= every {
            last_chat = Instant::now();
            sent_chats += 1;
            let _ = writer.send(text(serde_json::json!({ "t": "chat", "text": format!("측정용 채팅 {sent_chats}번") }))).await;
        }
        if writer.send(Message::Binary(vec![16, 255].into())).await.is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    let _ = writer.send(text(serde_json::json!({ "t": "leave" }))).await;
    let _ = writer.close().await;
    println!("peer: left");
}
