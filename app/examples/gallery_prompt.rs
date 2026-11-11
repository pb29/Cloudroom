//! 계정 입력 카드 갤러리. 진짜 Account 리듀서를 몰아 기준 화면의 상태를 만든다.
//! 실행: cargo run -p cloudroom-app --example gallery_prompt [저장폴더]
//! 키: ctrl+n / ctrl+p 다음·이전 장면, ctrl+t 테마 바꾸기. 폴더를 주면 장면×테마 PNG를 찍고 끝낸다.
//! 상호작용 모드에서는 입력과 눈 버튼이 로컬 Account에 연결된다(서버 요청은 곧바로 오류로 답한다).
use cloudroom_app::prompt::{PromptCard, PromptEvent};
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_logic::account::{Account, ApiError, Effect, Input, PromptView};
use cloudroom_logic::fields::PromptStep;
use cloudroom_logic::settings::Settings;
use gpui_kit::*;
use serde_json::{json, Value};
use std::{collections::VecDeque, path::PathBuf, time::Duration};

const NOW: i64 = 1_000_000;

/// 리듀서를 몰고 가는 쪽. 효과 중 Persist는 바로 끝내고 Api는 대기열에 둔다.
struct Drv {
    acct: Account,
    prefs: Settings,
    apis: VecDeque<u64>,
}

impl Drv {
    fn new() -> Self {
        Self { acct: Account::new(), prefs: Settings::default(), apis: VecDeque::new() }
    }

    fn send(&mut self, input: Input) {
        let mut queue = VecDeque::from([input]);
        while let Some(i) = queue.pop_front() {
            for e in self.acct.handle(NOW, &mut self.prefs, i) {
                match e {
                    Effect::Persist { request: Some(r) } => queue.push_back(Input::PersistFinished { request: r }),
                    Effect::Api { request, .. } => self.apis.push_back(request),
                    _ => {}
                }
            }
        }
    }

    fn typ(&mut self, s: &str) { self.send(Input::Typed(s.to_string())); }

    fn reply(&mut self, result: Result<Value, &str>) {
        if let Some(request) = self.apis.pop_front() {
            self.send(Input::ApiFinished { request, result: result.map_err(|e| ApiError(e.to_string())) });
        }
    }

    fn view(&self) -> Option<PromptView> { self.acct.prompt_view(NOW) }

    fn show(&mut self, step: PromptStep) {
        self.send(Input::Show { step, value: String::new(), error: String::new(), cancelable: false });
    }

    /// ID 입력 뒤 서버가 사용 가능 여부를 답하는 장면까지.
    fn username(&mut self, name: &str, available: bool) {
        self.show(PromptStep::Username);
        self.typ(name);
        self.send(Input::Submit);
        self.reply(Ok(json!({"valid": true, "available": available})));
    }
}

/// 장면 이름과 그 상태를 만드는 함수.
type Scenario = (&'static str, fn(&mut Drv));

const SCENARIOS: &[Scenario] = &[
    ("prompt_username", |d| d.show(PromptStep::Username)),
    ("prompt_username_typed", |d| { d.show(PromptStep::Username); d.typ("sample_user"); }),
    ("prompt_password", |d| d.username("sample_user", true)),
    ("prompt_password_typed", |d| { d.username("sample_user", true); d.typ("Sample1234"); }),
    ("prompt_password_visible", |d| { d.username("sample_user", true); d.typ("Sample1234"); d.send(Input::TogglePasswordVisible); }),
    ("prompt_password_weak_error", |d| { d.username("sample_user", true); d.typ("abcdefgh"); d.send(Input::Submit); }),
    ("prompt_confirm", |d| { d.username("sample_user", true); d.typ("Sample1234"); d.send(Input::Submit); }),
    ("prompt_confirm_mismatch", |d| { d.username("sample_user", true); d.typ("Sample1234"); d.send(Input::Submit); d.typ("Sample12345"); d.send(Input::Submit); }),
    ("prompt_login", |d| d.username("sample_user", false)),
    ("prompt_login_typed", |d| { d.username("sample_user", false); d.typ("Sample1234"); }),
    ("prompt_login_wrong_password", |d| {
        d.username("sample_user", false); d.typ("Sample1234!"); d.send(Input::Submit);
        d.reply(Err(r#"invalid_credentials|{"attempts":2,"max":5}"#));
    }),
    ("prompt_login_locked", |d| {
        d.username("sample_user", false); d.typ("Sample1234!"); d.send(Input::Submit);
        d.reply(Err(r#"locked|{"retryAfter":180}"#));
    }),
    ("prompt_handle", |d| d.show(PromptStep::Handle)),
    ("prompt_handle_typed", |d| { d.show(PromptStep::Handle); d.typ("sample"); }),
    ("prompt_handle_taken", |d| {
        d.show(PromptStep::Handle); d.typ("taken"); d.send(Input::Submit);
        d.reply(Ok(json!({"valid": true, "available": false})));
    }),
    ("prompt_nickname", |d| { d.prefs.handle = Some("sample".into()); d.show(PromptStep::Nickname); }),
    ("prompt_nickname_typed", |d| { d.prefs.handle = Some("sample".into()); d.show(PromptStep::Nickname); d.typ("하늘"); }),
    ("prompt_nickname_guest", |d| d.show(PromptStep::Nickname)),
    ("prompt_handle_change_from_settings", |d| { d.prefs.token = Some("t".into()); d.prefs.handle = Some("moon".into()); d.send(Input::ChangeHandle); }),
    ("prompt_nickname_change_from_settings", |d| { d.prefs.token = Some("t".into()); d.prefs.nickname = "하늘".into(); d.prefs.handle = Some("moon".into()); d.send(Input::ChangeNickname); }),
];

fn next_theme(t: ThemeId) -> ThemeId {
    match t { ThemeId::Cloudroom => ThemeId::Pastel, ThemeId::Pastel => ThemeId::Darkcloud, ThemeId::Darkcloud => ThemeId::Cloudroom }
}

/// 카드와 로컬 Account를 이은 화면.
struct Gallery {
    card: Entity<PromptCard>,
    drv: Drv,
    idx: usize,
    theme: ThemeId,
    focus: FocusHandle,
}

impl Gallery {
    fn load(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.idx = idx % SCENARIOS.len();
        self.drv = Drv::new();
        (SCENARIOS[self.idx].1)(&mut self.drv);
        self.refresh(window, cx);
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = self.drv.view() { self.card.update(cx, |c, cx| c.set_view(v, window, cx)); }
        cx.notify();
    }

    fn set_theme(&mut self, id: ThemeId, cx: &mut Context<Self>) {
        self.theme = id;
        self.card.update(cx, |c, cx| c.set_theme(Theme::get(id), cx));
        cx.notify();
    }

    /// 카드의 동작을 리듀서 입력으로 바꿔 넣는다.
    fn on_event(&mut self, ev: &PromptEvent, window: &mut Window, cx: &mut Context<Self>) {
        let input = match ev {
            PromptEvent::Typed(s) => Input::Typed(s.clone()),
            PromptEvent::Enter => Input::Enter,
            PromptEvent::Submit => Input::Submit,
            PromptEvent::Back => Input::Back,
            PromptEvent::Link => Input::LinkClicked,
            PromptEvent::Extra => Input::RandomNickname { pick: "구름".into() },
            PromptEvent::Extra2 => Input::UseHandleAsNickname,
            PromptEvent::ToggleEye => Input::TogglePasswordVisible,
        };
        self.drv.send(input);
        // 서버가 없으니 요청은 오류로 답한다.
        while !self.drv.apis.is_empty() { self.drv.reply(Err("offline_demo")); }
        self.refresh(window, cx);
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = format!("{} / {}  {}  (ctrl+n ctrl+p ctrl+t)", self.idx + 1, SCENARIOS.len(), SCENARIOS[self.idx].0);
        div().size_full().relative().track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if !ev.keystroke.modifiers.control { return; }
                match ev.keystroke.key.as_str() {
                    "n" => this.load(this.idx + 1, window, cx),
                    "p" => this.load(this.idx + SCENARIOS.len() - 1, window, cx),
                    "t" => { let n = next_theme(this.theme); this.set_theme(n, cx); }
                    _ => {}
                }
            }))
            .child(self.card.clone())
            .child(div().absolute().left(px(8.0)).bottom(px(6.0)).text_size(px(12.0)).text_color(rgb(0x335566)).child(name))
    }
}

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
            window_min_size: Some(size(px(714.0), px(519.0))),
            titlebar: Some(TitlebarOptions { title: Some("gallery_prompt".into()), ..Default::default() }),
            ..Default::default()
        };
        let capture = out.is_some();
        let (handle, gallery) = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| {
            let card = cx.new(|cx| PromptCard::new(Theme::get(ThemeId::Cloudroom), window, cx));
            cx.subscribe_in(&card, window, |this: &mut Gallery, _, ev: &PromptEvent, window, cx| this.on_event(ev, window, cx)).detach();
            let mut g = Gallery { card, drv: Drv::new(), idx: 0, theme: ThemeId::Cloudroom, focus: cx.focus_handle() };
            g.load(0, window, cx);
            g
        })).expect("window");
        let _ = capture;
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            for (tname, id) in [("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud)] {
                for (i, (name, _)) in SCENARIOS.iter().enumerate() {
                    let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| gallery.update(cx, |g, cx| { g.set_theme(id, cx); g.load(i, window, cx); })));
                    cx.background_executor().timer(Duration::from_millis(250)).await;
                    // 가려진 창은 스스로 다시 그리지 않으므로 직접 한 번 그린 뒤 찍는다.
                    let shot = cx.update(|cx| cx.update_window(handle, |_, window, cx| { window.draw(cx).clear(cx); window.render_to_image() })).and_then(|r| r);
                    match shot {
                        Ok(img) => { let p = dir.join(format!("{name}__{tname}.png")); img.save(&p).expect("save"); println!("saved {}", p.display()); }
                        Err(e) => println!("capture failed: {e:#}"),
                    }
                }
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
