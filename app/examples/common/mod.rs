//! 예제들이 함께 쓰는 점검 도구: 로컬 서버 확인, 호스트와 창 띄우기, 장면 찍기, 결과 세기, 조건 기다리기.
//! 예제마다 `mod common;`으로 끌어 쓴다. 쓰지 않는 도구가 있어도 경고하지 않게 한다.
#![allow(dead_code)]
use cloudroom_app::{assets, host::Host, root::Root, theme::ThemeId};
use cloudroom_core::shim::{AppHandle, CoreEvent};
use gpui::*;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

/// 기준 창 크기와 최소 크기.
pub const WINDOW: (f32, f32) = (951.0, 692.0);
pub const MIN_WINDOW: (f32, f32) = (714.0, 519.0);
/// 조건을 다시 보는 간격.
const POLL_MS: u64 = 50;

static PASSED: AtomicU32 = AtomicU32::new(0);
static FAILED: AtomicU32 = AtomicU32::new(0);
static SKIPPED: AtomicU32 = AtomicU32::new(0);

/// 호스트가 창보다 먼저 사라지지 않게 잡아 둔다.
struct Keep(Entity<Host>);
impl Global for Keep {}

/// 기준 크기의 창 설정. 제목을 주면 제목 줄에 적는다.
pub fn window_options(title: Option<&str>, cx: &App) -> WindowOptions {
    sized_options(title, WINDOW, cx)
}

/// 크기를 정한 창 설정.
pub fn sized_options(title: Option<&str>, (w, h): (f32, f32), cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(w), px(h)), cx))),
        titlebar: title.map(|title| TitlebarOptions { title: Some(title.to_string().into()), ..Default::default() }),
        ..Default::default()
    }
}

/// 기준 크기에 실행 파일과 같은 최소 크기를 둔 창 설정.
pub fn app_window_options(title: Option<&str>, cx: &App) -> WindowOptions {
    WindowOptions { window_min_size: Some(size(px(MIN_WINDOW.0), px(MIN_WINDOW.1))), ..window_options(title, cx) }
}

/// 설정 파일이 로컬 서버를 가리키는지 확인한다. 실제 서버와 실제 설정을 건드리지 않게 켜기 전에 부른다.
pub fn require_local_server() -> String {
    let url = cloudroom_core::load_settings().server_url;
    assert!(url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1"), "로컬 서버가 아니다: {url}");
    url
}

/// 로컬 서버인지 확인하고 core를 켠다. `application().run` 전에 부른다.
pub fn start_core() -> (AppHandle, tokio::sync::mpsc::UnboundedReceiver<CoreEvent>) {
    require_local_server();
    cloudroom_core::start(assets::resources_dir())
}

/// 실제 호스트와 뿌리 화면이 붙은 창.
pub struct Stage {
    pub host: Entity<Host>,
    pub root: Entity<Root>,
    pub handle: AnyWindowHandle,
}

impl Stage {
    /// 기준 크기의 창으로 띄운다.
    pub fn open(core: AppHandle, events: tokio::sync::mpsc::UnboundedReceiver<CoreEvent>, cx: &mut App) -> Self {
        let options = window_options(None, cx);
        Self::open_with(core, events, options, cx)
    }

    /// 호스트를 만들고 창을 열어 뿌리 화면을 붙인 뒤 호스트를 시작한다. `gpui_component::init`도 여기서 부른다.
    pub fn open_with(core: AppHandle, events: tokio::sync::mpsc::UnboundedReceiver<CoreEvent>, options: WindowOptions, cx: &mut App) -> Self {
        gpui_component::init(cx);
        cloudroom_app::font::init(cx);
        let host = cx.new(|cx| Host::with_core(core, events, cx));
        cx.set_global(Keep(host.clone()));
        let for_window = host.clone();
        let (handle, root) = cloudroom_app::open_window(options, cx, move |window, cx| {
            Host::attach_window(&for_window, window, cx);
            cx.new(|cx| Root::new(for_window.clone(), window, cx))
        })
        .expect("window");
        host.update(cx, |host, cx| host.begin(cx));
        Self { host, root, handle }
    }
}

/// 찍힌 BGRA8 이미지를 PNG로 저장한다.
pub fn save_png(img: &BgraImage, path: &Path) {
    let size = img.size();
    let mut rgba = Vec::with_capacity(img.as_bytes().len());
    for p in img.pixels() {
        rgba.extend_from_slice(&[p[2], p[1], p[0], p[3]]); // BGRA -> RGBA
    }
    let raw = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, rgba).expect("pixel buffer matches dimensions");
    let mut file = std::fs::File::create(path).expect("save");
    image::DynamicImage::ImageRgba8(raw).write_to(&mut file, image::ImageFormat::Png).expect("save");
}

/// 창을 다시 그려 PNG로 저장한다. 숨은 창은 저절로 다시 그리지 않으므로 찍기 전에 두 번 그린다.
pub fn capture(cx: &mut AsyncApp, handle: AnyWindowHandle, path: &Path) -> bool {
    let image = cx
        .update(|cx| {
            cx.update_window(handle, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
                window.render_to_image()
            })
        })
        .and_then(|result| result);
    match image {
        Ok(image) => {
            save_png(&image, path);
            true
        }
        Err(error) => {
            println!("{}: capture failed {error:#}", path.display());
            false
        }
    }
}

/// 갤러리의 창과 그림을 저장할 폴더.
pub struct Shots {
    pub handle: AnyWindowHandle,
    dir: PathBuf,
}

impl Shots {
    /// 조금 기다렸다가 창을 찍어 `<name>.png`로 저장한다.
    pub async fn take(&self, cx: &mut AsyncApp, name: &str, wait_ms: u64) {
        wait(cx, wait_ms).await;
        let path = self.dir.join(format!("{name}.png"));
        if capture(cx, self.handle, &path) {
            println!("saved {}", path.display());
        }
    }

    /// 창에서 할 일을 한다. 장면을 준비할 때 쓴다.
    pub fn window<R>(&self, cx: &mut AsyncApp, f: impl FnOnce(&mut Window, &mut App) -> R) {
        let _ = cx.update(|cx| cx.update_window(self.handle, |_, window, cx| f(window, cx)));
    }
}

/// 갤러리를 띄운다. 첫 인자로 폴더를 주면 `shoot`이 장면을 찍은 뒤 끝내고, 없으면 창을 닫을 때까지 둔다.
pub fn gallery<V: Render + 'static>(
    options: impl FnOnce(&App) -> WindowOptions + 'static,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    shoot: impl AsyncFnOnce(&mut AsyncApp, &Shots, Entity<V>) + 'static,
) {
    let out = std::env::args().nth(1).map(PathBuf::from);
    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);
        cloudroom_app::font::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = options(cx);
        let (handle, view) = cloudroom_app::open_window(options, cx, build).expect("window");
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            shoot(cx, &Shots { handle, dir }, view).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

/// 정해진 시간만큼 기다린다. 사라지는 것, 일어나지 않아야 하는 것, 애니메이션이 끝나기를 볼 때만 쓴다.
pub async fn wait(cx: &mut AsyncApp, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// 조건이 참이 될 때까지 기다린다. 시간 안에 참이 되면 true. 참이 될 일을 기다릴 때는 `wait` 대신 이것을 쓴다.
pub async fn until(cx: &mut AsyncApp, timeout_ms: u64, mut done: impl FnMut(&mut AsyncApp) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        if done(cx) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        cx.background_executor().timer(Duration::from_millis(POLL_MS)).await;
    }
}

/// 확인 하나의 결과를 적고 센다. tools/e2e.sh와 e2e.ps1이 PASS와 FAIL 줄을 읽는다.
pub fn check(name: &str, ok: bool) -> bool {
    if ok { &PASSED } else { &FAILED }.fetch_add(1, Ordering::Relaxed);
    println!("{} {name}", if ok { "PASS" } else { "FAIL" });
    ok
}

/// 돌릴 수 없어서 건너뛴 확인을 적는다.
pub fn skip(name: &str) {
    SKIPPED.fetch_add(1, Ordering::Relaxed);
    println!("SKIP {name}");
}

/// 지금까지 실패한 확인의 수.
pub fn failures() -> u32 {
    FAILED.load(Ordering::Relaxed)
}

/// 결과를 한 줄로 적고, 실패가 있으면 1을 돌려준다. 프로세스의 종료 코드로 쓴다.
pub fn report() -> i32 {
    println!("RESULT 통과 {}, 실패 {}, 건너뜀 {}", PASSED.load(Ordering::Relaxed), failures(), SKIPPED.load(Ordering::Relaxed));
    let _ = std::io::stdout().flush();
    if failures() > 0 { 1 } else { 0 }
}

/// 점검을 끝낸다. 결과를 적고, 실패가 있으면 종료 코드 1로 바로 끝내고 아니면 앱을 닫는다.
pub fn finish(cx: &mut AsyncApp) {
    if report() != 0 {
        std::process::exit(1);
    }
    cx.update(|cx| cx.quit());
}

/// 갤러리가 도는 세 테마와 파일 이름에 쓰는 이름.
pub fn themes() -> [(&'static str, ThemeId); 3] {
    [("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud)]
}

/// 다음 테마. 갤러리의 "테마 바꾸기" 버튼이 쓴다.
pub fn next_theme(id: ThemeId) -> ThemeId {
    match id {
        ThemeId::Cloudroom => ThemeId::Pastel,
        ThemeId::Pastel => ThemeId::Darkcloud,
        ThemeId::Darkcloud => ThemeId::Cloudroom,
    }
}
