//! 설정 갤러리: 홈 위에 설정 화면을 열고 다섯 탭을 본다. 호스트 없이 돌며, 바꾼 값은 갤러리가 들고 있는 설정에만 반영된다.
//! 실행: cargo run -p cloudroom-app --example gallery_settings [저장폴더]  (폴더를 주면 장면별, 테마별 PNG를 찍고 끝낸다)
use cloudroom_app::assets;
use cloudroom_app::changelog::{ChangelogDialog, ChangelogEvent};
use cloudroom_app::home::Home;
use cloudroom_app::settings::{Model, SettingsEvent, SettingsPanel, SettingsTab, TabEvent};
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_logic::changelog::{Direction, ScrollAnchor};
use cloudroom_logic::settings::Settings;
use cloudroom_logic::startup::OutputDevice;
use gpui::*;

mod common;

struct Gallery {
    model: Model,
    home: Entity<Home>,
    panel: Option<Entity<SettingsPanel>>,
    changelog: Option<Entity<ChangelogDialog>>,
}

impl Gallery {
    fn open(&mut self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.clone();
        let panel = cx.new(|cx| SettingsPanel::new(model, tab, window, cx));
        cx.subscribe_in(&panel, window, |this, _, ev: &SettingsEvent, window, cx| match ev {
            SettingsEvent::Close => {
                this.panel = None;
                cx.notify();
            }
            SettingsEvent::OpenChangelog => this.open_changelog(0, window, cx),
            // 호스트가 할 일 가운데 설정 고치기만 흉내 낸다.
            SettingsEvent::Tab(TabEvent::Edit { apply, save }) => {
                let apply = apply.clone();
                println!("Edit (save: {save})");
                this.change(cx, move |m| apply(&mut m.settings));
            }
            SettingsEvent::Tab(TabEvent::PreviewNotification(id)) => println!("PreviewNotification({id})"),
            SettingsEvent::Tab(_) => println!("다른 탭 이벤트"),
        })
        .detach();
        self.panel = Some(panel);
        cx.notify();
    }

    fn panel(&self) -> Entity<SettingsPanel> {
        self.panel.clone().expect("panel")
    }

    fn changelog(&self) -> Entity<ChangelogDialog> {
        self.changelog.clone().expect("changelog")
    }

    /// 변경사항 창을 연다. 닫으면 설정이 다시 키보드를 받는다.
    fn open_changelog(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let theme = self.model.theme;
        let dialog = cx.new(|cx| ChangelogDialog::new(theme, assets::changelog(), index, window, cx));
        cx.subscribe_in(&dialog, window, |this, _, _: &ChangelogEvent, window, cx| {
            this.changelog = None;
            if let Some(p) = &this.panel {
                p.update(cx, |p, cx| p.focus(window, cx));
            }
            cx.notify();
        })
        .detach();
        self.changelog = Some(dialog);
        cx.notify();
    }

    /// 모델을 고치고 화면에 옮긴다. 테마는 설정을 따라간다.
    fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Model)) {
        f(&mut self.model);
        self.model.theme = Theme::get(ThemeId::effective(&self.model.settings, false));
        let model = self.model.clone();
        self.home.update(cx, |h, cx| h.set_look(model.theme, model.settings.display_name(), cx));
        if let Some(p) = &self.panel {
            p.update(cx, |p, cx| p.set_model(model.clone(), cx));
        }
        if let Some(c) = &self.changelog {
            c.update(cx, |c, cx| c.set_theme(model.theme, cx));
        }
        cx.notify();
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full().relative().child(self.home.clone());
        match &self.panel {
            Some(p) => root = root.child(p.clone()),
            // 닫힌 뒤에는 아무 데나 눌러 다시 연다.
            None => root = root.child(div().id("reopen").absolute().top_0().left_0().size_full().on_click(cx.listener(|this, _, window, cx| this.open(SettingsTab::Sound, window, cx)))),
        }
        root.children(self.changelog.clone())
    }
}

/// 실제 소리 폴더의 묶음과 알림음에, 꾸민 계정과 출력 장치를 얹은 모델.
fn demo_model() -> Model {
    let catalog = assets::load_sound_catalog(&assets::resources_dir());
    let settings = Settings { nickname: "수줍은 수달".into(), handle: Some("otter".into()), token: Some("token".into()), ..Settings::default() };
    let device = |id: &str, name: &str| OutputDevice { id: id.into(), name: name.into() };
    let devices = [device("a", "스피커 (Realtek High Definition Audio)"), device("b", "헤드폰 (USB Audio DAC)")];
    // 개발 빌드 표시는 빌드와 상관없이 같은 값으로 그린다.
    Model { build: Some(("abc1234".into(), Some(1_794_400_000))), ..Model::build(Theme::get(ThemeId::Cloudroom), settings, &devices, &catalog) }
}

fn main() {
    common::gallery(
        |cx| common::app_window_options(Some("gallery_settings"), cx),
        |window, cx| cx.new(|cx| {
            let model = demo_model();
            let home = cx.new(|cx| Home::new(model.theme, model.settings.display_name(), window, cx));
            let mut g = Gallery { model, home, panel: None, changelog: None };
            g.open(SettingsTab::Sound, window, cx);
            g
        }),
        async |cx, shots, gallery| {
            // 장면을 하나 준비한다: 설정을 고치고, 탭을 고르고, 스크롤을 정한다.
            let scene = |cx: &mut AsyncApp, tab: SettingsTab, bottom: bool, f: &dyn Fn(&mut Settings)| {
                cx.update(|cx| {
                    gallery.update(cx, |g, cx| g.change(cx, |m| f(&mut m.settings)));
                    let panel = gallery.read(cx).panel();
                    panel.update(cx, |p, cx| p.set_tab(tab, cx));
                    let scroll = panel.read(cx).scroll().clone();
                    scroll.update(cx, |s, cx| {
                        s.set_scroll_top(if bottom { 1.0e6 } else { 0.0 }, cx);
                        s.force_bar(bottom, cx);
                    });
                });
            };
            let draw_twice = |cx: &mut AsyncApp| {
                shots.window(cx, |window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                });
            };
            for (theme, id) in common::themes() {
                let base = move |s: &mut Settings| {
                    *s = Settings { nickname: "수줍은 수달".into(), handle: Some("otter".into()), token: Some("token".into()), theme: id.setting().into(), ..Settings::default() };
                };
                use SettingsTab as T;
                scene(cx, T::Sound, false, &base);
                shots.take(cx, &format!("settings_sound__{theme}"), 600).await;
                // 스피커 드롭다운을 연 모습.
                let device = cx.update(|cx| gallery.read(cx).panel().read(cx).contents().sound.read(cx).device_dropdown().clone());
                shots.window(cx, |window, cx| device.update(cx, |d, cx| d.open(window, cx)));
                shots.take(cx, &format!("settings_sound_device_dropdown__{theme}"), 600).await;
                cx.update(|cx| device.update(cx, |d, cx| d.close(cx)));
                // 맨 아래로 내려 효과 구역과 스크롤바를 본다. 스크롤 범위가 잡힌 뒤에 한 번 더 내린다.
                scene(cx, T::Sound, true, &base);
                draw_twice(cx);
                scene(cx, T::Sound, true, &base);
                shots.take(cx, &format!("settings_sound_scrolled__{theme}"), 600).await;
                scene(cx, T::Sound, true, &|s| {
                    base(s);
                    s.channel_balance_enabled = false;
                });
                shots.take(cx, &format!("settings_sound_balance_off__{theme}"), 600).await;

                scene(cx, T::Display, false, &base);
                shots.take(cx, &format!("settings_display__{theme}"), 600).await;
                scene(cx, T::Display, false, &|s| {
                    base(s);
                    s.chat_scale = 130;
                });
                shots.take(cx, &format!("settings_display_chat_scale_130__{theme}"), 600).await;
                // 시스템 연동을 켜면 테마가 라이트 쪽으로 정해지므로 테마별로 찍을 필요가 없다.
                if id == ThemeId::Cloudroom {
                    scene(cx, T::Display, false, &|s| {
                        base(s);
                        s.system_theme = true;
                    });
                    shots.take(cx, &format!("settings_display_system_sync__{theme}"), 600).await;
                }

                scene(cx, T::Notify, false, &base);
                shots.take(cx, &format!("settings_notify__{theme}"), 600).await;

                scene(cx, T::System, false, &base);
                shots.take(cx, &format!("settings_system__{theme}"), 600).await;
                // 전송 방식의 도움말 팝업을 하나씩 연 모습.
                let helps: Vec<_> = cx.update(|cx| gallery.read(cx).panel().read(cx).contents().system.read(cx).helps().cloned().collect());
                for (i, help) in helps.iter().enumerate() {
                    cx.update(|cx| help.update(cx, |h, cx| h.set_open(true, cx)));
                    shots.take(cx, &format!("settings_system_help_{i}__{theme}"), 600).await;
                    cx.update(|cx| help.update(cx, |h, cx| h.set_open(false, cx)));
                }
                let logging = |s: &mut Settings| {
                    base(s);
                    s.log_enabled = true;
                };
                scene(cx, T::System, false, &logging);
                shots.take(cx, &format!("settings_system_logging_on__{theme}"), 600).await;
                scene(cx, T::System, true, &logging);
                draw_twice(cx);
                scene(cx, T::System, true, &logging);
                shots.take(cx, &format!("settings_system_scrolled__{theme}"), 600).await;

                scene(cx, T::Account, false, &base);
                shots.take(cx, &format!("settings_account__{theme}"), 600).await;
                scene(cx, T::Account, false, &|s| {
                    base(s);
                    (s.nickname, s.handle, s.token, s.is_guest) = (String::new(), None, None, true);
                });
                shots.take(cx, &format!("settings_account_guest__{theme}"), 600).await;

                // 이모지 고르는 창: 처음 모습과 맨 아래로 내린 모습.
                scene(cx, T::Account, false, &base);
                cx.update(|cx| gallery.read(cx).panel().update(cx, |p, cx| p.open_emoji_picker(cx)));
                shots.take(cx, &format!("emoji_picker__{theme}"), 600).await;
                cx.update(|cx| {
                    let scroll = gallery.read(cx).panel().read(cx).picker().expect("picker").read(cx).scroll().clone();
                    scroll.update(cx, |s, cx| {
                        s.scroll_to_bottom(cx);
                        s.force_bar(true, cx);
                    });
                });
                shots.take(cx, &format!("emoji_picker_scrolled__{theme}"), 600).await;
                // 고르면 닫히고 계정 탭의 이모지가 바뀐다.
                cx.update(|cx| {
                    let picker = gallery.read(cx).panel().read(cx).picker().expect("picker").clone();
                    picker.update(cx, |_, cx| cx.emit(cloudroom_app::emoji_picker::PickerEvent::Chosen("1f427".into())));
                });
                shots.take(cx, &format!("emoji_picked__{theme}"), 600).await;

                // 변경사항 창: 최신 버전, 그리고 긴 버전을 맨 아래로 내려 안내를 띄운 모습.
                scene(cx, T::System, false, &base);
                shots.window(cx, |window, cx| gallery.update(cx, |g, cx| g.open_changelog(0, window, cx)));
                shots.take(cx, &format!("changelog_dialog__{theme}"), 600).await;
                cx.update(|cx| {
                    gallery.read(cx).changelog().update(cx, |c, cx| {
                        c.show(2, ScrollAnchor::Bottom, cx);
                        c.set_hint(Some(Direction::Down));
                    })
                });
                shots.take(cx, &format!("changelog_dialog_long_bottom__{theme}"), 600).await;
                cx.update(|cx| {
                    gallery.read(cx).changelog().update(cx, |c, cx| {
                        c.show(4, ScrollAnchor::Top, cx);
                        c.set_hint(Some(Direction::Up));
                    })
                });
                shots.take(cx, &format!("changelog_dialog_tagline__{theme}"), 600).await;
                cx.update(|cx| gallery.update(cx, |g, cx| {
                    g.changelog = None;
                    cx.notify();
                }));
            }
        },
    );
}
