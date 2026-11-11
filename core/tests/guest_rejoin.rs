//! 게스트 자리 되찾기를 고치지 않은 로컬 서버에 붙여 확인한다. client/tests/guest-rejoin.test.js의 일곱 장면을 옮겼다.
//! 구름 접속 리듀서(cloudroom_logic::session)를 그대로 돌리고, 연결 효과만 이 파일의 작은 웹소켓 전송으로 실행한다.
//! 서버 실행 파일(target/debug/cloudroom-server)이 없으면 건너뛴다. 먼저 `cargo build -p cloudroom-server`를 한다.
use cloudroom_logic::seat_returns::{find_return_seat, latest_return_seat, remember_seat};
use cloudroom_logic::session::{ConnectParams, Effect, Input, Intent, Session, View};
use cloudroom_logic::settings::{RoomTicket, Settings};
use futures_util::{SinkExt, StreamExt};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::header::SEC_WEBSOCKET_PROTOCOL, Message};

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// 서버로 보낼 것.
enum Out {
    Text(String),
    Close,
}

/// 연결에서 올라온 것.
enum Ev {
    Message { id: u64, raw: String },
    Closed { id: u64 },
}

/// 열려 있는 연결 하나.
struct Peer {
    out: mpsc::UnboundedSender<Out>,
    closed: Arc<AtomicBool>,
}

/// 리듀서와 설정을 든 시험용 클라이언트.
struct Client {
    s: Session,
    p: Settings,
    tx: mpsc::UnboundedSender<Ev>,
    rx: mpsc::UnboundedReceiver<Ev>,
    active: Option<Peer>,
    /// 지금까지의 연결 요청.
    calls: Vec<ConnectParams>,
    /// console.error로 나온 줄.
    errors: Vec<String>,
    /// 연결 요청을 실패시킬지.
    fail_connect: bool,
}

impl Client {
    fn new(url: &str) -> Self {
        Self::with_settings(Settings { server_url: url.to_owned(), is_guest: true, nickname: "Test guest".into(), ..Settings::default() })
    }

    fn with_settings(p: Settings) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self { s: Session::new(false), p, tx, rx, active: None, calls: Vec::new(), errors: Vec::new(), fail_connect: false }
    }

    /// 웹소켓을 열고 입장 요청을 보낸 뒤, 처음 받은 메시지들을 돌려준다 (core::connect_session과 같은 순서).
    async fn connect(&mut self, params: &ConnectParams) -> Result<Vec<String>, String> {
        let address = format!("{}ws?nick=TestGuest", params.server_url.replace("http:", "ws:"));
        let mut request = address.into_client_request().map_err(|e| e.to_string())?;
        request.headers_mut().insert(SEC_WEBSOCKET_PROTOCOL, "cloudroom-v1".parse().unwrap());
        let (stream, _) = tokio_tungstenite::connect_async(request).await.map_err(|e| format!("websocket_connect: {e}"))?;
        let (mut writer, mut reader) = stream.split();
        let sounds = serde_json::json!({ "t": "sounds", "key": "plastic", "mouse": "plastic", "pen": "paper", "emoji": "1f4a7" });
        writer.send(Message::Text(sounds.to_string().into())).await.map_err(|e| e.to_string())?;
        let control = if let Some(key) = params.resume_key.as_ref().filter(|key| !key.is_empty()) {
            serde_json::json!({ "t": "resume", "code": params.code, "key": key, "ticket": params.ticket, "gid": params.gid })
        } else if params.random {
            serde_json::json!({ "t": "join_random", "gid": params.gid })
        } else if params.create {
            serde_json::json!({ "t": "create", "public": params.public, "chat": params.chat, "gid": params.gid })
        } else {
            serde_json::json!({ "t": "join", "code": params.code, "gid": params.gid })
        };
        writer.send(Message::Text(control.to_string().into())).await.map_err(|e| e.to_string())?;
        // joined 뒤에는 자리 키가 든 resume까지 함께 받는다. 첫 메시지가 joined가 아니면(게스트 식별 값 gid, 오류) 그것만 돌려주고,
        // 나머지는 이벤트로 온다. 그래서 입장을 기다릴 때는 리듀서가 들어왔다고 할 때까지 본다.
        let mut messages = Vec::new();
        let mut awaiting_resume = false;
        loop {
            match tokio::time::timeout(Duration::from_secs(5), reader.next()).await.map_err(|_| "No joined/resume response".to_owned())? {
                Some(Ok(Message::Text(text))) => {
                    let kind = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v.get("t").and_then(|t| t.as_str()).map(str::to_owned));
                    if messages.is_empty() {
                        awaiting_resume = kind.as_deref() == Some("joined");
                    }
                    messages.push(text.to_string());
                    if !awaiting_resume || kind.as_deref() == Some("resume") {
                        break;
                    }
                }
                Some(Ok(_)) => {}
                Some(Err(error)) => return Err(format!("websocket_receive: {error}")),
                None => return Err("websocket_closed_before_join".into()),
            }
        }
        // 그 뒤의 메시지와 닫힘은 이벤트로 올린다.
        let (out, mut outgoing) = mpsc::unbounded_channel::<Out>();
        let closed = Arc::new(AtomicBool::new(false));
        let (events, id, done) = (self.tx.clone(), params.connection_id, closed.clone());
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    message = outgoing.recv() => match message {
                        Some(Out::Text(text)) => { let _ = writer.send(Message::Text(text.into())).await; }
                        Some(Out::Close) | None => { let _ = writer.close().await; }
                    },
                    incoming = reader.next() => match incoming {
                        Some(Ok(Message::Text(text))) => { let _ = events.send(Ev::Message { id, raw: text.to_string() }); }
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                        Some(Ok(_)) => {}
                    },
                }
            }
            done.store(true, Ordering::SeqCst);
            let _ = events.send(Ev::Closed { id });
        });
        self.active = Some(Peer { out, closed });
        Ok(messages)
    }

    async fn disconnect(&mut self, leave: bool) {
        let Some(peer) = self.active.take() else { return };
        if peer.closed.load(Ordering::SeqCst) {
            return;
        }
        if leave {
            let _ = peer.out.send(Out::Text(serde_json::json!({ "t": "leave" }).to_string()));
        }
        let _ = peer.out.send(Out::Close);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !peer.closed.load(Ordering::SeqCst) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// 입력 하나를 넣고, 이어지는 효과를 모두 실행한다.
    async fn feed(&mut self, input: Input) {
        let mut queue = VecDeque::from([input]);
        while let Some(input) = queue.pop_front() {
            for effect in self.s.handle(now_ms(), &mut self.p, input) {
                match effect {
                    Effect::Connect(params) => {
                        self.calls.push((*params).clone());
                        let result = if self.fail_connect { Err("temporary connection failure".to_owned()) } else { self.connect(&params).await };
                        queue.push_back(Input::ConnectFinished { attempt: params.connection_id, result });
                    }
                    Effect::Disconnect { leave } => {
                        self.disconnect(leave).await;
                        queue.push_back(Input::DisconnectFinished { result: Ok(()) });
                    }
                    Effect::CheckReachable { check, .. } => queue.push_back(Input::Reachable { check, ok: true }),
                    Effect::ConsoleError(line) => self.errors.push(line),
                    // 타이머, 저장, 화면과 소리는 이 시험에서 쓰지 않는다.
                    _ => {}
                }
            }
        }
    }

    /// 연결에서 올라온 이벤트를 리듀서에 넣는다.
    async fn settle(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            let input = match event {
                Ev::Message { id, raw } => Input::ServerMessage { connection_id: id, raw, notified: false, toasted: false },
                Ev::Closed { id } => Input::Closed { connection_id: id, reason: "closed".into() },
            };
            self.feed(input).await;
        }
    }

    async fn until(&mut self, label: &str, predicate: impl Fn(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.settle().await;
            if predicate(self) {
                return;
            }
            assert!(Instant::now() < deadline, "{label}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// 입장을 시도하고 연결 요청이 끝날 때까지 기다린다. 들어왔는지는 보지 않는다.
    async fn try_enter(&mut self, intent: Intent, code: Option<&str>) {
        self.feed(Input::Enter { intent, code: code.map(str::to_owned) }).await;
        self.until("입장이 끝나지 않음", |c| !c.s.is_attempting()).await;
    }

    /// 입장해서 구름 안에 들어올 때까지 기다린다.
    async fn enter(&mut self, intent: Intent, code: Option<&str>) {
        self.try_enter(intent, code).await;
        self.until("구름에 들어오지 못함", |c| c.s.is_joined() && !c.s.is_attempting()).await;
    }

    async fn leave(&mut self) {
        self.feed(Input::Leave { keep_seat: true }).await;
        self.settle().await;
    }

    async fn publish(&mut self) {
        let peer = self.active.as_ref().expect("연결");
        let _ = peer.out.send(Out::Text(serde_json::json!({ "t": "visibility", "public": true }).to_string()));
        self.until("공개로 바뀌지 않음", |c| c.s.room_public()).await;
    }

    fn offline_members(&self) -> usize {
        self.s.members().iter().filter(|m| m.offline.0).count()
    }

    fn last_call(&self) -> &ConnectParams {
        self.calls.last().expect("연결 요청")
    }
}

/// 두 클라이언트의 이벤트를 함께 돌리며 조건을 기다린다.
async fn until_both(a: &mut Client, b: &mut Client, label: &str, predicate: impl Fn(&mut Client, &mut Client) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        a.settle().await;
        b.settle().await;
        if predicate(a, b) {
            return;
        }
        assert!(Instant::now() < deadline, "{label}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn server_executable() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/debug").join(if cfg!(windows) { "cloudroom-server.exe" } else { "cloudroom-server" })
}

/// 서버를 켜고 듣기 시작할 때까지 기다린다.
fn start_server(port: u16, data: &std::path::Path) -> Child {
    let mut child = Command::new(server_executable())
        .env("PORT", port.to_string())
        .env("CLOUDROOM_DATA", data)
        .env("CLOUDROOM_TRUST_PROXY", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("server");
    let stderr = child.stderr.take().expect("stderr");
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("listening") {
                let _ = ready_tx.send(());
            }
        }
    });
    ready_rx.recv_timeout(Duration::from_secs(10)).expect("server did not start");
    child
}

fn stop_server(server: &mut Child) {
    let _ = server.kill();
    let _ = server.wait();
}

/// 끝날 때 서버와 자료 폴더를 치운다.
struct Cleanup {
    server: Child,
    data: PathBuf,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        stop_server(&mut self.server);
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guest_seat_recovery_against_the_unmodified_local_server() {
    if !server_executable().exists() {
        eprintln!("cloudroom-server가 없어 건너뜀: cargo build -p cloudroom-server");
        return;
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0").expect("port").local_addr().expect("address").port();
    let data = std::env::temp_dir().join(format!("cloudroom-guest-test-{}-{port}", std::process::id()));
    std::fs::create_dir_all(&data).expect("data dir");
    let mut world = Cleanup { server: start_server(port, &data), data: data.clone() };
    let url = format!("http://127.0.0.1:{port}/");
    let mut guest = Client::new(&url);

    // 1. 바로 돌아오거나 A → B → A로 돌아와도 같은 자리이고, 끊긴 내 자리가 남지 않는다.
    guest.enter(Intent::Create, None).await;
    let code = guest.s.room_code().to_owned();
    let slot = guest.s.my_slot();
    let original_key = guest.p.resume_key.clone();
    assert!(guest.s.is_joined() && code.len() == 6 && original_key.is_some());
    guest.leave().await;
    guest.enter(Intent::Create, None).await;
    guest.leave().await;
    guest.enter(Intent::Join, Some(&code)).await;
    assert_eq!(guest.s.my_slot(), slot);
    assert_eq!(guest.s.members().len(), 1);
    assert_eq!(guest.offline_members(), 0);
    assert_ne!(guest.p.resume_key, original_key);
    assert_eq!(guest.last_call().resume_key, original_key);

    // 2. 홈의 돌아가기는 이전 자리로 복귀하고, 무작위 참가는 그러지 않는다.
    guest.publish().await;
    let code = guest.s.room_code().to_owned();
    let slot = guest.s.my_slot();
    guest.leave().await;
    assert_eq!(latest_return_seat(&mut guest.p, now_ms()).map(|seat| seat.code.clone()), Some(code.clone()));
    // 떠난 뒤라 들어갈 공개 구름이 없을 수도 있다. 여기서는 자리 키를 쓰지 않았는지만 본다.
    guest.try_enter(Intent::Random, None).await;
    assert_eq!(guest.last_call().resume_key, None);
    guest.leave().await;
    let back = latest_return_seat(&mut guest.p, now_ms()).map(|seat| seat.code.clone()).expect("seat");
    guest.enter(Intent::Join, Some(&back)).await;
    assert_eq!(guest.s.room_code(), code);
    assert_eq!(guest.s.my_slot(), slot);
    assert_eq!(guest.s.members().len() - guest.offline_members(), 1);

    // 3. 저장한 키는 다시 켠 뒤에도 쓰이고, 옛 연결의 늦은 이벤트가 새 자리를 지우지 못한다.
    let code = guest.s.room_code().to_owned();
    guest.leave().await;
    let mut restarted = Client::with_settings(guest.p.clone());
    restarted.enter(Intent::Join, Some(&code)).await;
    assert_eq!(restarted.s.members().len(), 1);
    restarted.feed(Input::ServerMessage { connection_id: 0, raw: serde_json::json!({ "t": "left" }).to_string(), notified: false, toasted: false }).await;
    restarted.feed(Input::Closed { connection_id: 0, reason: "late old close".into() }).await;
    assert!(restarted.s.is_joined());
    assert!(restarted.p.resume_key.is_some());
    restarted.leave().await;
    // 같은 설정 파일을 쓰는 셈이므로 다시 켠 쪽의 설정을 이어받는다.
    guest.p = restarted.p.clone();

    // 4. not_found는 없는 키만 버리고 보통 참가를 한 번 다시 한다.
    let mut host = Client::new(&url);
    host.enter(Intent::Create, None).await;
    let code = host.s.room_code().to_owned();
    remember_seat(&mut guest.p, &code, "missing-key", false, true, now_ms());
    let before = guest.calls.len();
    guest.enter(Intent::Join, Some(&code)).await;
    guest.until("참가하지 못함", |c| c.s.is_joined()).await;
    let attempts = &guest.calls[before..];
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].resume_key.as_deref(), Some("missing-key"));
    assert_eq!(attempts[1].resume_key, None);
    guest.until("참가자 둘이 보이지 않음", |c| c.s.members().len() == 2).await;
    assert_eq!(guest.offline_members(), 0);
    guest.leave().await;
    host.leave().await;

    // 5. 떠나자마자 다시 들어와도 앞선 끊기를 기다린다.
    guest.enter(Intent::Create, None).await;
    let code = guest.s.room_code().to_owned();
    guest.feed(Input::Leave { keep_seat: true }).await;
    guest.enter(Intent::Join, Some(&code)).await;
    assert_eq!(guest.s.members().len(), 1);
    assert_eq!(guest.offline_members(), 0);

    // 6. 연결 실패는 키를 지우지 않아 다시 돌아올 수 있다.
    let code = guest.s.room_code().to_owned();
    guest.leave().await;
    let key = find_return_seat(&mut guest.p, Some(&code), now_ms()).map(|seat| seat.key.clone()).expect("key");
    guest.fail_connect = true;
    guest.try_enter(Intent::Join, Some(&code)).await;
    assert!(!guest.s.is_joined());
    assert!(guest.errors.iter().any(|line| line.contains("temporary connection failure")), "{:?}", guest.errors);
    assert_eq!(find_return_seat(&mut guest.p, Some(&code), now_ms()).map(|seat| seat.key.clone()), Some(key));
    guest.fail_connect = false;
    guest.enter(Intent::Join, Some(&code)).await;
    assert_eq!(guest.s.members().len(), 1);

    // 7. 서버를 다시 켠 뒤에는 클라이언트의 입장권으로 구름을 설정, 호스트와 함께 되살린다.
    guest.leave().await;
    let mut host = Client::new(&url);
    let mut other = Client::new(&url);
    host.p.pin_public = true;
    host.p.pin_chat = true;
    host.enter(Intent::Create, None).await;
    assert!(host.s.room_public());
    assert!(host.s.room_chat());
    assert!(host.s.chat_lock_at() > now_ms(), "chat can still be turned off right after creation");
    let code = host.s.room_code().to_owned();
    other.enter(Intent::Join, Some(&code)).await;
    until_both(&mut host, &mut other, "tickets were not issued", |h, o| h.p.room_ticket.is_some() && o.p.room_ticket.is_some() && h.s.members().len() == 2).await;
    let used_ticket = other.p.room_ticket.as_ref().map(|ticket| ticket.token.clone()).expect("ticket");
    let resume = serde_json::json!({ "t": "resume", "code": code, "key": other.p.resume_key, "ticket": used_ticket });
    assert!(resume.to_string().len() < 1024);
    let host_slot = host.s.my_slot();

    stop_server(&mut world.server);
    until_both(&mut host, &mut other, "clients did not enter reconnect mode", |h, o| h.s.is_reconnecting() && o.s.is_reconnecting()).await;
    assert_eq!(host.s.view(), View::Session);
    assert_eq!(host.s.members().len(), 2, "members stay on screen while reconnecting");
    world.server = start_server(port, &data);

    // 호스트가 아닌 쪽이 먼저 돌아와, 원래 호스트가 올 때까지 구름을 지킨다.
    other.feed(Input::Enter { intent: Intent::Resume, code: None }).await;
    other.until("non-host did not restore", |c| c.s.is_joined()).await;
    assert!(!other.s.is_reconnecting());
    assert_eq!(other.s.room_code(), code);
    assert!(other.s.room_public());
    assert!(other.s.room_chat());
    host.feed(Input::Enter { intent: Intent::Resume, code: None }).await;
    host.until("host did not restore", |c| c.s.is_joined() && c.s.members().len() == 2).await;
    assert_eq!(host.s.my_slot(), host_slot);
    assert_eq!(host.s.room_host(), host_slot);
    other.until("host was not restored for the other member", |c| c.s.room_host() == host_slot).await;

    // 한 번 쓴 입장권으로는 자리를 다시 되살릴 수 없다.
    let mut thief = Client::new(&url);
    thief.p.resume_code = Some(code.clone());
    thief.p.resume_key = Some("stale".into());
    thief.p.room_ticket = Some(RoomTicket { code: code.clone(), token: used_ticket });
    thief.feed(Input::Enter { intent: Intent::Resume, code: None }).await;
    // 서버의 거절이 올 때까지 기다린다. 연결이 닫히고 복귀 값이 지워지면 끝난 것이다.
    thief.until("서버가 답하지 않음", |c| !c.s.is_attempting() && c.active.as_ref().is_none_or(|peer| peer.closed.load(Ordering::SeqCst))).await;
    assert!(!thief.s.is_joined(), "a ticket cannot restore a seat twice");
}
