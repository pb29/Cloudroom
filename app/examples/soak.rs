//! 측정용: 실행 파일처럼 창을 띄워 두기만 한다. CPU와 메모리를 밖에서(ps, Activity Monitor) 잰다.
//! 실행 파일과 달리 중복 실행 확인, 트레이, 입력 모니터링 안내가 없어서 설치된 Cloudroom이나 시스템 권한 창을 건드리지 않는다.
//! 반드시 HOME을 빈 폴더로 두고, 그 안의 settings.json이 로컬 서버(http://localhost:포트)를 가리키게 한 뒤 실행한다.
//! 실행: HOME=<빈 폴더> cargo run --profile dist -p cloudroom-app --example soak [초] [--create <저장폴더>]
//! `--create`를 주면 구름을 띄우고 코드를 <저장폴더>/code.txt에 적는다. core의 e2e_peer 예제가 그 코드로 들어와 입력을 보낸다.
use cloudroom_app::{assets, home::HomeEvent, host::Host, root::Root};
use gpui_kit::*;
use std::{path::PathBuf, time::Duration};

struct Keep(#[allow(dead_code)] Entity<Host>);
impl Global for Keep {}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let seconds: u64 = args.first().and_then(|a| a.parse().ok()).unwrap_or(30);
    let create: Option<PathBuf> = args.iter().position(|a| a == "--create").and_then(|at| args.get(at + 1)).map(PathBuf::from);
    let url = cloudroom_core::load_settings().server_url;
    assert!(url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1"), "로컬 서버가 아니다: {url}");
    let (core, events) = cloudroom_core::start(assets::resources_dir());
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let host = cx.new(|cx| Host::new(core, events, cx));
        cx.set_global(Keep(host.clone()));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
            window_min_size: Some(size(px(714.0), px(519.0))),
            titlebar: Some(TitlebarOptions { title: Some("Cloudroom soak".into()), ..Default::default() }),
            ..Default::default()
        };
        let for_window = host.clone();
        let (_, root) = gpui_kit::open_window(options, cx, move |window, cx| {
            Host::attach_window(&for_window, window, cx);
            cx.new(|cx| Root::new(for_window.clone(), window, cx))
        })
        .expect("window");
        host.update(cx, |host, cx| host.begin(cx));
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.spawn(async move |cx| {
            let executor = cx.background_executor().clone();
            if let Some(dir) = create {
                executor.timer(Duration::from_millis(2500)).await;
                let home = cx.update(|cx| root.read(cx).home().clone());
                cx.update(|cx| home.update(cx, |_, cx| cx.emit(HomeEvent::Create)));
                // 구름이 생길 때까지 기다린다. Windows에서는 1.5초로 모자랄 때가 있었다.
                let mut code = String::new();
                for _ in 0..50 {
                    executor.timer(Duration::from_millis(300)).await;
                    code = cx.update(|cx| host.read(cx).room.code.clone());
                    if !code.is_empty() { break; }
                }
                std::fs::create_dir_all(&dir).ok();
                let _ = std::fs::write(dir.join("code.txt"), &code);
                println!("soak: created {code}");
            }
            // 켠 지 4초 뒤의 화면을 적는다. 구름 안에서 꺼졌다가 다시 켜졌을 때 그 구름으로 돌아왔는지 볼 때 쓴다.
            executor.timer(Duration::from_secs(4.min(seconds))).await;
            let (view, code, members) = cx.update(|cx| {
                let host = host.read(cx);
                (host.view(), host.room.code.clone(), host.room.members.len())
            });
            println!("soak: view={view:?} code={code} members={members}");
            executor.timer(Duration::from_secs(seconds.saturating_sub(4))).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
