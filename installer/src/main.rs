// Cloudroom 설치 프로그램. 하나의 실행 파일이 설치/업데이트/제거를 모두 맡는다.
//  - 설치 프로그램(Cloudroom64Setup.exe): 뒤에 압축한 앱이 붙어 있다. 실행하면 설치 화면이 나온다.
//  - 업데이트: 앱의 자동 업데이트가 `/P /UPDATE /R`로 실행한다. 질문 없이 설치하고 앱을 다시 실행한다.
//  - 제거 프로그램(설치 폴더의 uninstall.exe): 설치 프로그램 본체만 복사한 것이다. 제어판의 제거가 실행한다.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("Cloudroom 설치 프로그램은 Windows에서만 사용합니다.");
}

#[cfg(windows)]
mod install;
#[cfg(windows)]
mod payload;
#[cfg(windows)]
mod sys;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod uninstall;

#[cfg(windows)]
mod app {
    use super::{install, payload, sys, ui::{self, Event, Mode, Msg, Notifier}, uninstall};
    use std::{
        path::PathBuf,
        process::Command,
        sync::{Arc, Mutex},
        thread,
        time::Duration,
    };
    #[derive(Default)]
    struct Args {
        uninstall: bool,
        stage2: bool,
        update: bool,
        relaunch: bool,
        keep: bool,
        no_system: bool,
        /// 화면 없이 제거한다. (`/silent`, 설정 파일까지 지우려면 `/deletesettings`)
        silent: bool,
        delete_settings: bool,
        dir: Option<PathBuf>,
    }

    impl Args {
        fn parse() -> Self {
            let mut args = Args::default();
            for raw in std::env::args().skip(1) {
                let lower = raw.to_ascii_lowercase();
                match lower.as_str() {
                    "/uninstall" => args.uninstall = true,
                    "/stage2" => args.stage2 = true,
                    "/update" => args.update = true,
                    "/r" | "/relaunch" => args.relaunch = true,
                    "/keep" => args.keep = true,
                    "/nosystem" => args.no_system = true,
                    "/silent" => args.silent = true,
                    "/deletesettings" => args.delete_settings = true,
                    // /P(passive)는 업데이트 모드에서 항상 질문 없이 진행하므로 따로 구분하지 않는다.
                    "/p" | "/passive" | "/s" => {}
                    // 절대 경로만 받는다. (빈 값이나 상대 경로로 엉뚱한 곳에 설치하지 않도록)
                    _ if lower.starts_with("/d=") => args.dir = Some(PathBuf::from(raw[3..].trim_matches('"'))).filter(|dir| dir.is_absolute()),
                    _ => {}
                }
            }
            args
        }
    }

    struct Shared {
        mode: Mode,
        args: Args,
        exe: PathBuf,
        payload: Option<payload::Payload>,
        dir: Option<PathBuf>,
        /// 설치가 끝까지 성공했으면 그 앱.
        installed_app: Mutex<Option<PathBuf>>,
    }

    pub fn main() {
        let args = Args::parse();
        let Ok(exe) = std::env::current_exe() else { return };
        // 앱에서 물려받은 작업 폴더가 설치 폴더 안이면 이 프로세스가 그 폴더를 붙잡아 지울 수 없다.
        let _ = std::env::set_current_dir(std::env::temp_dir());
        let payload = payload::locate(&exe);
        let uninstall = args.uninstall || payload.is_none();

        // 제거 프로그램은 설치 폴더 안의 자기 파일을 지울 수 없으므로, 임시 폴더에 복사해서 다시 실행한다.
        if uninstall && !args.stage2 {
            let copy = std::env::temp_dir().join(format!("cloudroom-uninstall-{}.exe", std::process::id()));
            if std::fs::copy(&exe, &copy).is_ok() {
                let mut command = Command::new(&copy);
                command.args(std::env::args().skip(1)).args(["/uninstall", "/stage2"]);
                if command.spawn().is_ok() {
                    return;
                }
            }
        }

        let mode = if uninstall {
            Mode::Uninstall
        } else if args.update {
            Mode::Update
        } else {
            Mode::Install
        };
        let dir = match mode {
            Mode::Uninstall => args.dir.clone().or_else(sys::registered_install_dir),
            _ => Some(args.dir.clone().or_else(sys::registered_install_dir).unwrap_or_else(sys::default_install_dir)),
        };
        if mode == Mode::Uninstall && args.silent {
            if let Some(dir) = dir.as_ref().filter(|dir| dir.exists()) {
                let settings = uninstall::Settings { delete_settings: args.delete_settings, system: !args.no_system };
                let _ = uninstall::run(dir, &settings, &mut |_| {});
            }
            if args.stage2 && !args.keep {
                sys::delete_later(&[exe]);
            }
            return;
        }
        run_ui(Arc::new(Shared { mode, args, exe, payload, dir, installed_app: Mutex::new(None) }));
    }

    fn run_ui(shared: Arc<Shared>) {
        let shown = ui::run(shared.mode, &mut |event, window| match event {
            Event::Ready => match shared.mode {
                Mode::Uninstall if shared.dir.as_ref().is_none_or(|dir| !dir.exists()) => window.send(Msg::Fail("설치 정보를 찾지 못했습니다.".into())),
                // 업데이트는 묻지 않고 바로 시작한다.
                Mode::Update => start_install(shared.clone(), window.clone()),
                _ => {}
            },
            Event::Start(delete_settings) if shared.mode == Mode::Uninstall => start_uninstall(shared.clone(), window.clone(), delete_settings),
            Event::Start(_) => start_install(shared.clone(), window.clone()),
            Event::Launch => launch(&shared),
        });
        // 창을 띄우지 못했어도 업데이트는 끝낸다. 앱이 이미 꺼진 뒤라 그냥 끝내면 다시 켜 줄 것이 없다.
        if shown.is_err() && shared.mode == Mode::Update {
            install_now(&shared, &mut |_| {}).ok();
            launch(&shared);
        }
        // 설치에 성공했거나 제거한 뒤에는 이 파일을 지운다. (중간에 닫거나 실패하면 다시 쓸 수 있게 남긴다)
        let finished = if shared.mode == Mode::Uninstall { shared.args.stage2 } else { shared.installed_app.lock().unwrap().is_some() };
        if finished && !shared.args.keep {
            sys::delete_later(&[shared.exe.clone()]);
        }
    }

    /// 설치된 앱을 켠다. 업데이트에 실패했다면 그대로 남은 이전 버전을 켜고, 앱이 재시도 안내를 띄우게 한다.
    fn launch(shared: &Shared) {
        let Some(dir) = &shared.dir else { return };
        let result = match shared.installed_app.lock().unwrap().as_ref() {
            Some(app) => sys::launch(app, &[]),
            None => sys::launch(&install::installed_app(dir), &["--update-failed"]),
        };
        if let Err(error) = result {
            sys::fail(dir, &format!("launch failed: {error}"));
        }
    }

    fn install_now(shared: &Shared, progress: &mut dyn FnMut(f32)) -> Result<(), String> {
        let (Some(payload), Some(dir)) = (&shared.payload, &shared.dir) else { return Err("설치 파일이 올바르지 않습니다.".into()) };
        let settings = install::Settings { update: shared.mode == Mode::Update, system: !shared.args.no_system };
        let app = install::run(&shared.exe, payload, dir, &settings, progress).inspect_err(|message| sys::fail(dir, &format!("install error: {message}")))?;
        *shared.installed_app.lock().unwrap() = Some(app);
        Ok(())
    }

    fn start_install(shared: Arc<Shared>, window: Notifier) {
        thread::spawn(move || {
            let result = install_now(&shared, &mut |percent| window.send(Msg::Progress(percent)));
            let relaunch = shared.mode == Mode::Update && shared.args.relaunch;
            let succeeded = result.is_ok();
            if relaunch {
                launch(&shared);
            }
            if succeeded || !relaunch {
                window.send(result.map_or_else(Msg::Fail, |()| Msg::Done));
            }
            // 업데이트는 잠깐 완료 화면을 보여 준 뒤 스스로 닫는다.
            if relaunch || succeeded && shared.mode == Mode::Update {
                thread::sleep(Duration::from_millis(if succeeded { 1200 } else { 500 }));
                window.send(Msg::Close);
            }
        });
    }

    fn start_uninstall(shared: Arc<Shared>, window: Notifier, delete_settings: bool) {
        thread::spawn(move || {
            let Some(dir) = shared.dir.as_ref() else { return };
            let settings = uninstall::Settings { delete_settings, system: !shared.args.no_system };
            let result = uninstall::run(dir, &settings, &mut |percent| window.send(Msg::Progress(percent)));
            window.send(result.map_or_else(Msg::Fail, |()| Msg::Done));
        });
    }
}

#[cfg(windows)]
fn main() {
    app::main();
}
