//! 측정용: 실행 파일처럼 창을 띄워 두기만 한다. CPU와 메모리를 밖에서(ps, Activity Monitor) 잰다.
//! 실행 파일과 달리 중복 실행 확인, 트레이, 입력 모니터링 안내가 없어서 설치된 Cloudroom이나 시스템 권한 창을 건드리지 않는다.
//! 반드시 HOME을 빈 폴더로 두고, 그 안의 settings.json이 로컬 서버(http://localhost:포트)를 가리키게 한 뒤 실행한다.
//! 실행: HOME=<빈 폴더> cargo run --profile dist -p cloudroom-app --example soak [초] [--create <저장폴더>]
//! `--create`를 주면 구름을 띄우고 코드를 <저장폴더>/code.txt에 적는다. core의 e2e_peer 예제가 그 코드로 들어와 입력을 보낸다.
use cloudroom_app::home::HomeEvent;
use common::{Stage, until, wait};
use std::path::PathBuf;

mod common;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let seconds: u64 = args.first().and_then(|a| a.parse().ok()).unwrap_or(30);
    let create: Option<PathBuf> = args.iter().position(|a| a == "--create").and_then(|at| args.get(at + 1)).map(PathBuf::from);
    let (core, events) = common::start_core();
    gpui_platform::application().run(move |cx| {
        let options = common::app_window_options(Some("Cloudroom soak"), cx);
        let Stage { host, root, .. } = Stage::open_with(core, events, options, cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.spawn(async move |cx| {
            if let Some(dir) = create {
                wait(cx, 2500).await;
                let home = cx.update(|cx| root.read(cx).home().clone());
                cx.update(|cx| home.update(cx, |_, cx| cx.emit(HomeEvent::Create)));
                // 구름이 생길 때까지 기다린다. Windows에서는 1.5초로 모자랄 때가 있었다.
                until(cx, 15_000, |cx| !cx.update(|cx| host.read(cx).room().code.is_empty())).await;
                let code = cx.update(|cx| host.read(cx).room().code.clone());
                std::fs::create_dir_all(&dir).ok();
                let _ = std::fs::write(dir.join("code.txt"), &code);
                println!("soak: created {code}");
            }
            // 켠 지 4초 뒤의 화면을 적는다. 구름 안에서 꺼졌다가 다시 켜졌을 때 그 구름으로 돌아왔는지 볼 때 쓴다.
            wait(cx, 4.min(seconds) * 1000).await;
            let (view, code, members) = cx.update(|cx| {
                let host = host.read(cx);
                (host.view(), host.room().code.clone(), host.room().members.len())
            });
            println!("soak: view={view:?} code={code} members={members}");
            wait(cx, seconds.saturating_sub(4) * 1000).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
