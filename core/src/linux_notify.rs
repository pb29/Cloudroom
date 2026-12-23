//! Linux의 알림(org.freedesktop.Notifications). 보낸 연결이 끊기면 GNOME이 알림을 지우므로, 스레드 하나가 연결 하나를 계속 쥐고 차례로 보낸다.
use std::{collections::HashMap, path::PathBuf, sync::{mpsc, OnceLock}};
use zbus::{blocking::Connection, zvariant::Value};

pub enum Request {
    Show { title: String, body: String, picture: Option<PathBuf> },
    Clear,
}

pub fn send(request: Request) {
    static WORKER: OnceLock<mpsc::Sender<Request>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();
        let _ = std::thread::Builder::new().name("cloudroom-notify".into()).spawn(move || run(receiver));
        sender
    });
    let _ = worker.send(request);
}

fn run(requests: mpsc::Receiver<Request>) {
    let (mut bus, mut shown) = (None, Vec::new());
    for request in requests {
        if let Err(error) = handle(request, &mut bus, &mut shown) {
            crate::diagnostic_log(format!("chat notification failed: {error}"));
            bus = None;
        }
    }
}

fn handle(request: Request, bus: &mut Option<Connection>, shown: &mut Vec<u32>) -> zbus::Result<()> {
    let bus = match bus {
        Some(bus) => bus,
        None => bus.insert(Connection::session()?),
    };
    match request {
        Request::Show { title, body, picture } => {
            // 본문은 서식 문자열이라 특수 문자를 바꿔 쓴다.
            let body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            let picture = picture.map(|path| path.to_string_lossy().into_owned());
            let mut hints = HashMap::from([("desktop-entry", Value::from(crate::LINUX_APP_ID))]);
            hints.extend(picture.as_deref().map(|path| ("image-path", Value::from(path))));
            let reply = bus.call_method(Some(NAME), PATH, Some(NAME), "Notify", &("Cloudroom", 0u32, crate::LINUX_APP_ID, title, body, [""; 0].as_slice(), hints, -1i32))?;
            shown.push(reply.body().deserialize()?);
        }
        Request::Clear => {
            for id in shown.drain(..) {
                // 이미 닫힌 알림이면 오류가 온다.
                let _ = bus.call_method(Some(NAME), PATH, Some(NAME), "CloseNotification", &id);
            }
        }
    }
    Ok(())
}

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
