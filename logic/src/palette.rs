//! style.css의 테마 팔레트(:root와 [data-theme] 블록)를 변수 체인까지 풀어 Rust 값으로 옮긴 모듈.
//
// 색 채널은 0.0..=255.0(반올림 전), 알파는 0.0..=1.0이다. 모든 값 옆의 `css Lnnn`은 style.css 줄 번호다.
//
// 캐스케이드 메모: `:root[data-theme="pastel"] { --hl: #b1dafd }`(css L2)는 특이도가 `:root`(L4)보다 높아
// 줄 순서와 관계없이 이긴다. `--sky: var(--hl)`, `--hl-text: var(--hl)`, 모든 color-mix()는 `:root` 요소에서
// 계산되므로 파스텔의 hl 값으로 풀린다.

/// 앱 테마(main.js THEMES, L315).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    /// 구름(기본 라이트). `data-theme="cloudroom"`은 전용 블록이 없어 `:root` 값 그대로다.
    Cloudroom,
    /// 파스텔. css L2.
    Pastel,
    /// 먹구름(다크). css L12-L24.
    Darkcloud,
}

/// RGBA 색. rgb는 0..=255 실수, a는 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    /// 빨강 0..=255.
    pub r: f32,
    /// 초록 0..=255.
    pub g: f32,
    /// 파랑 0..=255.
    pub b: f32,
    /// 알파 0..=1.
    pub a: f32,
}

impl Rgba {
    /// 정수 채널과 실수 알파로 만든다.
    pub const fn new(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self { r: r as f32, g: g as f32, b: b as f32, a }
    }
    /// 0xRRGGBB 불투명 색.
    pub const fn hex(v: u32) -> Self {
        Self::new((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.0)
    }
    /// 0xRRGGBBAA 색(CSS #rrggbbaa).
    pub const fn hexa(v: u32) -> Self {
        Self::new((v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, (v & 0xff) as f32 / 255.0)
    }
    /// 가장 가까운 정수 채널 [r, g, b, a]로 반올림한다.
    pub fn to_u8(self) -> [u8; 4] {
        let c = |v: f32, max: f32| (v.clamp(0.0, max) / max * 255.0).round() as u8;
        [c(self.r, 255.0), c(self.g, 255.0), c(self.b, 255.0), c(self.a, 1.0)]
    }
}

/// 흰색. css `white`/`#fff`.
pub const WHITE: Rgba = Rgba::new(255, 255, 255, 1.0);
/// `transparent` = rgba(0,0,0,0).
pub const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0.0);

/// CSS Color 5 `color-mix(in srgb, a pa%, b pb%)`. 알파 미리곱 보간, 합이 100% 미만이면 알파에 합/100을 곱한다.
pub fn color_mix_srgb_p(a: Rgba, pa: f32, b: Rgba, pb: f32) -> Rgba {
    let sum = pa + pb;
    if sum <= 0.0 {
        return TRANSPARENT;
    }
    let (wa, wb) = (pa / sum, pb / sum); // 합이 100이 아니면 정규화
    let alpha = a.a * wa + b.a * wb;
    let mult = (sum / 100.0).min(1.0); // 합 < 100%면 최종 알파에 곱한다
    if alpha <= 0.0 {
        return Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    }
    let ch = |ca: f32, cb: f32| (ca * a.a * wa + cb * b.a * wb) / alpha; // 미리곱 평균 후 알파로 나눔
    Rgba { r: ch(a.r, b.r), g: ch(a.g, b.g), b: ch(a.b, b.b), a: alpha * mult }
}

/// `color-mix(in srgb, a pa%, b)` — 두 번째 색의 비율은 생략되어 100 - pa. 소스의 모든 호출이 이 형태다.
pub fn color_mix_srgb(a: Rgba, pa: f32, b: Rgba) -> Rgba {
    color_mix_srgb_p(a, pa, b, 100.0 - pa)
}

/// box-shadow 한 겹(spread 없음).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// 가로 오프셋.
    pub dx: f32,
    /// 세로 오프셋.
    pub dy: f32,
    /// blur 반경.
    pub blur: f32,
    /// 색.
    pub color: Rgba,
}

/// 한 테마의 모든 색. 필드 이름은 CSS 사용자 지정 속성 이름의 `-`를 `_`로 바꾼 것이다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// 다크 여부(`color-scheme: dark`, css L13).
    pub dark: bool,
    /// `--sky` 하늘 배경. css L4 / 다크 L18.
    pub sky: Rgba,
    /// `--surface` 팝업·카드 바탕. css L4 / L18.
    pub surface: Rgba,
    /// `--on-accent` 강조색 위 글자. css L4 / L18.
    pub on_accent: Rgba,
    /// `--droplet` 설정 물방울. css L4 / L18.
    pub droplet: Rgba,
    /// `--entry` 코드 입력칸·찾기 버튼 바탕. css L4 / L23.
    pub entry: Rgba,
    /// `--hl` 강조색. css L4, 파스텔 L2, 다크 L14.
    pub hl: Rgba,
    /// `--hl-text` 기본 글자색. css L4(=hl) / L15.
    pub hl_text: Rgba,
    /// `--hl-soft` = mix(hl 70%, white). css L5 / L14.
    pub hl_soft: Rgba,
    /// `--hl-dark` = mix(hl 88%, #3a9af0). css L5 / L14.
    pub hl_dark: Rgba,
    /// `--hl-text-soft` = mix(hl-text 65%, white). css L6 / L15.
    pub hl_text_soft: Rgba,
    /// `--hl-text-dark` = mix(hl-text 88%, #3a9af0). css L6 / L15.
    pub hl_text_dark: Rgba,
    /// `--hl-pale` = mix(hl 14%, white). css L7 / L16.
    pub hl_pale: Rgba,
    /// `--hl-pale-2` = mix(hl 28%, white). css L7 / L16.
    pub hl_pale_2: Rgba,
    /// `--hl-mid` = mix(hl 55%, white). css L8 / L16.
    pub hl_mid: Rgba,
    /// `--hl-tint` = mix(hl 20%, transparent). css L9 / L17.
    pub hl_tint: Rgba,
    /// `--error-text`. 라이트는 정의가 없어 `var(--error-text, #df7373)` 대체값(css L54), 다크 L18.
    pub error_text: Rgba,
    /// `--cloud-top`. css L4 / L20.
    pub cloud_top: Rgba,
    /// `--cloud-base`. css L4 / L20.
    pub cloud_base: Rgba,
    /// `--cloud-bottom`. css L4 / L20.
    pub cloud_bottom: Rgba,
    /// `--cloud-mid`. css L4 / L21.
    pub cloud_mid: Rgba,
    /// `--cloud-low`. css L4 / L21.
    pub cloud_low: Rgba,
    /// `--cloud-foot`. css L4 / L21.
    pub cloud_foot: Rgba,
    /// `--cloud-glow`(소스에서 쓰이지 않음). css L4 / L22.
    pub cloud_glow: Rgba,
    /// `--cloud-glow-opacity`(쓰이지 않음). css L4 / L22.
    pub cloud_glow_opacity: f32,
    /// `--cloud-shadow-rgb`를 알파 1로 푼 색. 구름 그림자 색(drawCloud, main.js L267). css L4 / L22.
    pub cloud_shadow_rgb: Rgba,
    /// `--session-cloud-dy`(px). css L4.
    pub session_cloud_dy: f32,
    /// `--popup-shadow`. css L490. 테마와 무관.
    pub popup_shadow: Shadow,

    // ---- 아래는 CSS 변수가 아니라 규칙에 박힌 색(테마별 최종 계산 값) ----
    /// 카드류(setup-card, update-popup, toast, modal-card, dd-list) 그림자. 라이트 popup-shadow(css L491), 다크 0 12px 38px #0005(L443).
    pub card_shadow: Shadow,
    /// `.pill` 바탕. 라이트 rgba(243,248,254,.96)(css L118), 다크 surface(L443).
    pub pill_bg: Rgba,
    /// 설정 구름 채움. 라이트 rgba(247,252,255,.98)(css L156), 다크 surface(L444).
    pub settings_cloud_fill: Rgba,
    /// 모달 뒤 가림막 rgba(54,86,105,.34). css L208.
    pub scrim_modal: Rgba,
    /// 이모지 선택기 가림막 rgba(54,86,105,.28). css L255.
    pub scrim_emoji: Rgba,
    /// 설정 오버레이 가림막 rgba(0,0,0,.255). css L154.
    pub scrim_settings: Rgba,
    /// 툴팁류 그림자 0 2 8 rgba(46,100,140,.2). css L80, L238, L309.
    pub tip_shadow: Shadow,
    /// 세션 버튼(fab) 바탕. 라이트 surface(css L120), 다크 cloud-base(L496).
    pub fab_bg: Rgba,
    /// fab 그림자 0 2 8 rgba(46,100,140,.16). css L120.
    pub fab_shadow: Shadow,
    /// 음소거 중 fab 바탕 #fa5462. css L537(모든 테마).
    pub fab_mute_bg: Rgba,
    /// 음소거 중 fab 글자 #fff. css L537.
    pub fab_mute_fg: Rgba,
    /// `.switch` 꺼진 트랙. 라이트 #cfe3ef(css L144), 다크 hl-pale-2(L454).
    pub switch_off_bg: Rgba,
    /// `.toggle-row` 꺼진 트랙. 라이트 #cddfea(css L190), 다크 hl-pale-2(L454).
    pub toggle_off_bg: Rgba,
    /// 토글 손잡이. 라이트 surface(css L191), 다크 hl-text-soft(L457).
    pub toggle_knob: Rgba,
    /// 켜진 토글 손잡이. 라이트 surface(css L191), 다크 on-accent(L459).
    pub toggle_knob_checked: Rgba,
    /// `.toggle-row` 손잡이 그림자 0 1 3. 라이트 #608ba355(css L191), 다크 #0005(L457).
    pub toggle_knob_shadow: Shadow,
    /// `.switch` 손잡이 그림자 0 1 3. 라이트 rgba(47,121,166,.35)(css L145), 다크 #0005(L457).
    pub switch_knob_shadow: Shadow,
    /// 토글 호버 덮개 inset rgba(0,0,0,.05). css L488.
    pub toggle_hover_overlay: Rgba,
    /// 음량 말풍선 바탕 #75ccff. css L173.
    pub volume_tooltip_bg: Rgba,
    /// 음량 말풍선 글자 #fff. css L173.
    pub volume_tooltip_fg: Rgba,
    /// 슬라이더 손잡이 바탕. 라이트 surface(css L177), 다크 hl-text-dark(L461).
    pub slider_thumb_fill: Rgba,
    /// 홈 인사말 색. 라이트 #ffffff(css L32), 다크 hl-text-dark(L442).
    pub greeting_color: Rgba,
    /// 홈 인사말 그림자 0 2 8 rgba(118,177,208,.18). 다크는 없음(css L442 `text-shadow:none`).
    pub greeting_shadow: Option<Shadow>,
    /// 코드 입력 placeholder·입장·찾기 버튼 기본 글자. 라이트 rgba(255,255,255,.85)(css L67-68, L71), 다크 hl-text-soft(L447-448).
    pub home_idle_fg: Rgba,
    /// 코드 입력 글자. 라이트 on-accent(css L66), 다크 hl-text(L446).
    pub code_input_color: Rgba,
    /// 입장 버튼 호버 바탕. 라이트 mix(entry 40%, #fff)(css L69), 다크 hl-soft(L449).
    pub enter_hover_bg: Rgba,
    /// 입장 버튼 호버 글자. 라이트 hl-text(css L69), 다크 hl-text-dark(L449).
    pub enter_hover_fg: Rgba,
    /// 안내 문구 `.setup-hint`. 라이트 #94b8ca(css L53), 다크 hl-text-soft(L453).
    pub setup_hint: Rgba,
    /// 흐린 안내(버전, 해시, 표시 안내) #8a94a0. css L224, L227, L229, L231.
    pub muted_note: Rgba,
    /// 채팅 크기 예시 상자 = mix(hl 10%, transparent). css L341.
    pub chat_sample_bg: Rgba,
    /// 오프라인 멤버 이름 = mix(hl-text 50%, transparent). css L389.
    pub member_offline_name: Rgba,
    /// 켜진 `.switch` 트랙 덮개 = mix(hl 60%, transparent). 다크만(css L464).
    pub switch_on_overlay: Option<Rgba>,
    /// 세션 구름 몸통 그림자 0 6 18 rgba(47,111,153,.14). css L97.
    pub session_cloud_shadow: Shadow,
    /// 진정 말풍선 그림자 0 6 18 rgba(46,100,140,.28). css L414.
    pub calm_bubble_shadow: Shadow,
}

const fn shadow(dx: f32, dy: f32, blur: f32, color: Rgba) -> Shadow {
    Shadow { dx, dy, blur, color }
}

const HL_DARK_MIX: Rgba = Rgba::hex(0x3a9af0);
const POPUP_SHADOW: Shadow = shadow(0.0, 4.0, 16.0, Rgba::new(46, 120, 170, 0.22));
const TIP_SHADOW: Shadow = shadow(0.0, 2.0, 8.0, Rgba::new(46, 100, 140, 0.2));

/// 소스의 규칙 중 테마와 무관하게 같은 값을 갖는 필드를 채우는 공통 틀. 테마별 필드는 호출자가 덮어쓴다.
fn light(hl: Rgba) -> Palette {
    let hl_text = hl; // css L4 --hl-text: var(--hl)
    let surface = WHITE;
    Palette {
        dark: false,
        sky: hl, // css L4 --sky: var(--hl)
        surface,
        on_accent: WHITE,
        droplet: WHITE,
        entry: Rgba::hex(0xbbe1fd),
        hl,
        hl_text,
        hl_soft: color_mix_srgb(hl, 70.0, WHITE),
        hl_dark: color_mix_srgb(hl, 88.0, HL_DARK_MIX),
        hl_text_soft: color_mix_srgb(hl_text, 65.0, WHITE),
        hl_text_dark: color_mix_srgb(hl_text, 88.0, HL_DARK_MIX),
        hl_pale: color_mix_srgb(hl, 14.0, WHITE),
        hl_pale_2: color_mix_srgb(hl, 28.0, WHITE),
        hl_mid: color_mix_srgb(hl, 55.0, WHITE),
        hl_tint: color_mix_srgb(hl, 20.0, TRANSPARENT),
        error_text: Rgba::hex(0xdf7373),
        cloud_top: WHITE,
        cloud_base: Rgba::hex(0xf3f9ff),
        cloud_bottom: Rgba::hex(0xeff8ff),
        cloud_mid: Rgba::hex(0xf3f8fe),
        cloud_low: Rgba::hex(0xf1f8ff),
        cloud_foot: Rgba::hex(0xe0eefb),
        cloud_glow: Rgba::hex(0x9cc9f2),
        cloud_glow_opacity: 0.5,
        cloud_shadow_rgb: Rgba::new(79, 123, 153, 1.0),
        session_cloud_dy: 33.0,
        popup_shadow: POPUP_SHADOW,
        card_shadow: POPUP_SHADOW,
        pill_bg: Rgba::new(243, 248, 254, 0.96),
        settings_cloud_fill: Rgba::new(247, 252, 255, 0.98),
        scrim_modal: Rgba::new(54, 86, 105, 0.34),
        scrim_emoji: Rgba::new(54, 86, 105, 0.28),
        scrim_settings: Rgba::new(0, 0, 0, 0.255),
        tip_shadow: TIP_SHADOW,
        fab_bg: surface,
        fab_shadow: shadow(0.0, 2.0, 8.0, Rgba::new(46, 100, 140, 0.16)),
        fab_mute_bg: Rgba::hex(0xfa5462),
        fab_mute_fg: WHITE,
        switch_off_bg: Rgba::hex(0xcfe3ef),
        toggle_off_bg: Rgba::hex(0xcddfea),
        toggle_knob: surface,
        toggle_knob_checked: surface,
        toggle_knob_shadow: shadow(0.0, 1.0, 3.0, Rgba::hexa(0x608ba355)),
        switch_knob_shadow: shadow(0.0, 1.0, 3.0, Rgba::new(47, 121, 166, 0.35)),
        toggle_hover_overlay: Rgba::new(0, 0, 0, 0.05),
        volume_tooltip_bg: Rgba::hex(0x75ccff),
        volume_tooltip_fg: WHITE,
        slider_thumb_fill: surface,
        greeting_color: Rgba::hex(0xffffff),
        greeting_shadow: Some(shadow(0.0, 2.0, 8.0, Rgba::new(118, 177, 208, 0.18))),
        home_idle_fg: Rgba::new(255, 255, 255, 0.85),
        code_input_color: WHITE, // on-accent
        enter_hover_bg: color_mix_srgb(Rgba::hex(0xbbe1fd), 40.0, WHITE),
        enter_hover_fg: hl_text,
        setup_hint: Rgba::hex(0x94b8ca),
        muted_note: Rgba::hex(0x8a94a0),
        chat_sample_bg: color_mix_srgb(hl, 10.0, TRANSPARENT),
        member_offline_name: color_mix_srgb(hl_text, 50.0, TRANSPARENT),
        switch_on_overlay: None,
        session_cloud_shadow: shadow(0.0, 6.0, 18.0, Rgba::new(47, 111, 153, 0.14)),
        calm_bubble_shadow: shadow(0.0, 6.0, 18.0, Rgba::new(46, 100, 140, 0.28)),
    }
}

/// 먹구름 팔레트. css L12-L24의 명시 값과 L441-L464, L496의 선택자 덮어쓰기를 반영한다.
fn darkcloud() -> Palette {
    let base = light(Rgba::hex(0x4d7fab));
    let hl = Rgba::hex(0x4d7fab);
    let hl_text = Rgba::hex(0xd0dfed);
    let hl_text_soft = Rgba::hex(0xa0b4c9);
    let hl_text_dark = Rgba::hex(0xecf3fa);
    let hl_soft = Rgba::hex(0x3b5878);
    let hl_pale_2 = Rgba::hex(0x344a63);
    let surface = Rgba::hex(0x233145);
    let on_accent = Rgba::hex(0xeef5fb);
    let cloud = Rgba::hex(0x27374c);
    let dark_shadow = Rgba::hexa(0x00000055);
    Palette {
        dark: true,
        scrim_modal: Rgba::new(0, 0, 0, 0.45),
        scrim_emoji: Rgba::new(0, 0, 0, 0.38),
        // 볼륨 노브에 올렸을 때 뜨는 % 팝업
        volume_tooltip_bg: Rgba::hex(0x4d7fab),
        sky: Rgba::hex(0x101925),
        surface,
        on_accent,
        droplet: cloud,
        entry: Rgba::hex(0x344a63),
        hl,
        hl_text,
        hl_soft,
        hl_dark: Rgba::hex(0x6393be),
        hl_text_soft,
        hl_text_dark,
        hl_pale: Rgba::hex(0x293a50),
        hl_pale_2,
        hl_mid: Rgba::hex(0x3c536e),
        hl_tint: Rgba::hexa(0x4d7fab30),
        error_text: Rgba::hex(0xf39b9b),
        cloud_top: cloud,
        cloud_base: cloud,
        cloud_bottom: cloud,
        cloud_mid: cloud,
        cloud_low: cloud,
        cloud_foot: cloud,
        cloud_glow: cloud,
        cloud_glow_opacity: 0.0,
        cloud_shadow_rgb: Rgba::new(0, 0, 0, 1.0),
        card_shadow: shadow(0.0, 12.0, 38.0, dark_shadow),
        pill_bg: surface,
        settings_cloud_fill: surface,
        fab_bg: cloud, // cloud-base
        switch_off_bg: hl_pale_2,
        toggle_off_bg: hl_pale_2,
        toggle_knob: hl_text_soft,
        toggle_knob_checked: on_accent,
        toggle_knob_shadow: shadow(0.0, 1.0, 3.0, dark_shadow),
        switch_knob_shadow: shadow(0.0, 1.0, 3.0, dark_shadow),
        slider_thumb_fill: hl_text_dark,
        greeting_color: hl_text_dark,
        greeting_shadow: None,
        home_idle_fg: hl_text_soft,
        code_input_color: hl_text,
        enter_hover_bg: hl_soft,
        enter_hover_fg: hl_text_dark,
        setup_hint: hl_text_soft,
        chat_sample_bg: color_mix_srgb(hl, 10.0, TRANSPARENT),
        member_offline_name: color_mix_srgb(hl_text, 50.0, TRANSPARENT),
        switch_on_overlay: Some(color_mix_srgb(hl, 60.0, TRANSPARENT)),
        ..base
    }
}

/// 테마의 모든 색을 푼 팔레트.
pub fn palette(theme: Theme) -> Palette {
    match theme {
        Theme::Cloudroom => light(Rgba::hex(0x66ccff)), // css L4 --hl
        Theme::Pastel => light(Rgba::hex(0xb1dafd)),    // css L2
        Theme::Darkcloud => darkcloud(),
    }
}

/// 먹구름 선택자 덮어쓰기 (선택자, 속성, 값). css L441-L464, L496. 위 팔레트 필드에 이미 반영된 것도 있고,
// 네이티브 UI가 컴포넌트별로 따로 적용해야 하는 것(::after 화살표, 호버 등)도 있다. 값의 `var()`는 먹구름 팔레트 기준이다.
pub const DARK_THEME_OVERRIDES: &[(&str, &str, &str)] = &[
    (".subheading", "color", "var(--hl-text-dark)"),                                             // L441
    (".greeting", "color", "var(--hl-text-dark)"),                                               // L442
    (".greeting", "text-shadow", "none"),                                                        // L442
    (".setup-card, .update-popup, .toast, .modal-card, .dd-list, .pill", "background", "var(--surface)"), // L443
    (".setup-card, .update-popup, .toast, .modal-card, .dd-list, .pill", "box-shadow", "0 12px 38px #0005"), // L443
    (".settings-cloud path", "fill", "var(--surface)"),                                          // L444
    (".code-entry input", "color", "var(--hl-text)"),                                            // L446
    (".code-entry input::placeholder", "color", "var(--hl-text-soft)"),                          // L447
    (".enter-button, .search-button", "color", "var(--hl-text-soft)"),                           // L448
    (".enter-button:hover", "background", "var(--hl-soft)"),                                     // L449
    (".enter-button:hover", "color", "var(--hl-text-dark)"),                                     // L449
    (".search-button:hover, .search-button.returning, .search-button.returning:hover", "color", "var(--on-accent)"), // L450
    (".chat-input, .chat-input::placeholder", "color", "var(--hl-text)"),                        // L451-452
    (".setup-hint", "color", "var(--hl-text-soft)"),                                             // L453
    (".switch input, .toggle-row input", "background", "var(--hl-pale-2)"),                      // L454
    (".switch input:checked, .toggle-row input:checked", "background", "var(--hl)"),             // L455
    (".switch input::after, .toggle-row input::after", "background", "var(--hl-text-soft)"),     // L456-457
    (".switch input::after, .toggle-row input::after", "box-shadow", "0 1px 3px #0005"),         // L457
    (".switch input:checked::after, .toggle-row input:checked::after", "background", "var(--on-accent)"), // L458-459
    (".volume-slider::-webkit-slider-thumb, .menu-volume input::-webkit-slider-thumb", "background", "var(--hl-text-dark)"), // L460-461
    (".dd-button", "background-image", "none (흰 화살표 SVG 제거)"),                              // L462
    (".dd-button::after", "content", "\"\" (오른쪽 15px, 위 12px, 9x9, 오른쪽·아래 2px currentColor 테두리, rotate(45deg) 화살표)"), // L463
    (".switch input:checked::before", "background", "color-mix(in srgb, var(--hl) 60%, transparent)"), // L464
    (".session-fab", "background", "var(--cloud-base)"),                                         // L496
];

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-2;

    fn chk(name: &str, got: Rgba, want: [f32; 4]) {
        let ok = (got.r - want[0]).abs() < EPS
            && (got.g - want[1]).abs() < EPS
            && (got.b - want[2]).abs() < EPS
            && (got.a - want[3]).abs() < 1e-3;
        assert!(ok, "{name}: got {got:?}, want {want:?}");
    }

    #[test]
    fn mix_helper() {
        // 70% (102,204,255) + 30% white = (71.4+76.5, 142.8+76.5, 178.5+76.5) = (147.9, 219.3, 255)
        let m = color_mix_srgb(Rgba::hex(0x66ccff), 70.0, WHITE);
        chk("soft", m, [147.9, 219.3, 255.0, 1.0]);
        // 20% hl + 80% transparent: alpha = 1*.2 + 0*.8 = .2, 미리곱 rgb = hl*.2, 나누면 hl 그대로
        let t = color_mix_srgb(Rgba::hex(0x66ccff), 20.0, TRANSPARENT);
        chk("tint", t, [102.0, 204.0, 255.0, 0.2]);
        // 합이 100% 미만이면 알파에 곱한다: 30% red + 30% blue -> 정규화 50/50, 알파 0.6
        let m = color_mix_srgb_p(Rgba::hex(0xff0000), 30.0, Rgba::hex(0x0000ff), 30.0);
        chk("under100", m, [127.5, 0.0, 127.5, 0.6]);
        // 알파가 서로 다르면 미리곱: (255,0,0,1) 50% + (0,0,255,.5) 50%: a = .75, r = 255*.5/.75 = 170, b = 255*.25/.75 = 85
        let m = color_mix_srgb(Rgba::hex(0xff0000), 50.0, Rgba::new(0, 0, 255, 0.5));
        chk("premul", m, [170.0, 0.0, 85.0, 0.75]);
        // 둘 다 투명이면 투명
        assert_eq!(color_mix_srgb(TRANSPARENT, 50.0, TRANSPARENT).a, 0.0);
        assert_eq!(Rgba::hexa(0x4d7fab30).to_u8(), [77, 127, 171, 48]);
    }

    #[test]
    fn cloudroom_values() {
        let p = palette(Theme::Cloudroom);
        // hl = #66ccff = (102, 204, 255); 흰색 = 255
        chk("sky", p.sky, [102.0, 204.0, 255.0, 1.0]); // --sky: var(--hl)
        chk("hl_text", p.hl_text, [102.0, 204.0, 255.0, 1.0]); // --hl-text: var(--hl)
        chk("surface", p.surface, [255.0, 255.0, 255.0, 1.0]);
        chk("entry", p.entry, [187.0, 225.0, 253.0, 1.0]); // #bbe1fd = 0xbb,0xe1,0xfd
        // hl_soft = 70% hl + 30% white: 102*.7+255*.3 = 71.4+76.5 = 147.9; 204*.7+76.5 = 219.3; 255
        chk("hl_soft", p.hl_soft, [147.9, 219.3, 255.0, 1.0]);
        // hl_dark = 88% hl + 12% #3a9af0(58,154,240): 102*.88+58*.12 = 89.76+6.96 = 96.72; 204*.88+154*.12 = 179.52+18.48 = 198; 255*.88+240*.12 = 224.4+28.8 = 253.2
        chk("hl_dark", p.hl_dark, [96.72, 198.0, 253.2, 1.0]);
        // hl_text_soft = 65% + 35% white: 102*.65+89.25 = 66.3+89.25 = 155.55; 204*.65+89.25 = 132.6+89.25 = 221.85; 255
        chk("hl_text_soft", p.hl_text_soft, [155.55, 221.85, 255.0, 1.0]);
        chk("hl_text_dark", p.hl_text_dark, [96.72, 198.0, 253.2, 1.0]); // hl-text == hl 이므로 hl_dark와 같다
        // hl_pale = 14% hl + 86% white: 102*.14+219.3 = 14.28+219.3 = 233.58; 204*.14+219.3 = 28.56+219.3 = 247.86; 255
        chk("hl_pale", p.hl_pale, [233.58, 247.86, 255.0, 1.0]);
        // hl_pale_2 = 28% hl + 72% white: 28.56+183.6 = 212.16; 57.12+183.6 = 240.72; 255
        chk("hl_pale_2", p.hl_pale_2, [212.16, 240.72, 255.0, 1.0]);
        // hl_mid = 55% hl + 45% white: 56.1+114.75 = 170.85; 112.2+114.75 = 226.95; 255
        chk("hl_mid", p.hl_mid, [170.85, 226.95, 255.0, 1.0]);
        chk("hl_tint", p.hl_tint, [102.0, 204.0, 255.0, 0.2]); // 20% hl, 나머지 transparent
        chk("cloud_base", p.cloud_base, [243.0, 249.0, 255.0, 1.0]); // #f3f9ff
        chk("cloud_bottom", p.cloud_bottom, [239.0, 248.0, 255.0, 1.0]); // #eff8ff
        chk("cloud_foot", p.cloud_foot, [224.0, 238.0, 251.0, 1.0]); // #e0eefb
        chk("shadow_rgb", p.cloud_shadow_rgb, [79.0, 123.0, 153.0, 1.0]);
        chk("error_text", p.error_text, [223.0, 115.0, 115.0, 1.0]); // 대체값 #df7373
        // enter_hover_bg = 40% entry + 60% white: 187*.4+153 = 74.8+153 = 227.8; 225*.4+153 = 243; 253*.4+153 = 254.2
        chk("enter_hover_bg", p.enter_hover_bg, [227.8, 243.0, 254.2, 1.0]);
        chk("chat_sample_bg", p.chat_sample_bg, [102.0, 204.0, 255.0, 0.1]);
        chk("member_offline", p.member_offline_name, [102.0, 204.0, 255.0, 0.5]);
        // #608ba355: 0x60 = 96, 0x8b = 139, 0xa3 = 163, 0x55/255 = 85/255 = 0.3333
        chk("knob_shadow", p.toggle_knob_shadow.color, [96.0, 139.0, 163.0, 85.0 / 255.0]);
        assert!(p.switch_on_overlay.is_none() && !p.dark);
    }

    #[test]
    fn pastel_values() {
        let p = palette(Theme::Pastel);
        // hl = #b1dafd = (177, 218, 253). css L2가 :root의 hl보다 특이도가 높아 이긴다.
        chk("hl", p.hl, [177.0, 218.0, 253.0, 1.0]);
        chk("sky", p.sky, [177.0, 218.0, 253.0, 1.0]); // --sky: var(--hl)
        chk("hl_text", p.hl_text, [177.0, 218.0, 253.0, 1.0]);
        chk("entry", p.entry, [187.0, 225.0, 253.0, 1.0]); // 파스텔은 entry를 바꾸지 않는다
        // hl_soft = 70% hl + 30% white: 177*.7 = 123.9 + 76.5 = 200.4; 218*.7 = 152.6 + 76.5 = 229.1; 253*.7 = 177.1 + 76.5 = 253.6
        chk("hl_soft", p.hl_soft, [200.4, 229.1, 253.6, 1.0]);
        // hl_dark = 88% hl + 12% #3a9af0: 177*.88 = 155.76 + 58*.12 = 6.96 -> 162.72; 218*.88 = 191.84 + 18.48 -> 210.32; 253*.88 = 222.64 + 28.8 -> 251.44
        chk("hl_dark", p.hl_dark, [162.72, 210.32, 251.44, 1.0]);
        // hl_text_soft = 65% + 35% white (89.25): 177*.65 = 115.05 -> 204.3; 218*.65 = 141.7 -> 230.95; 253*.65 = 164.45 -> 253.7
        chk("hl_text_soft", p.hl_text_soft, [204.3, 230.95, 253.7, 1.0]);
        chk("hl_text_dark", p.hl_text_dark, [162.72, 210.32, 251.44, 1.0]); // hl-text == hl
        // hl_pale = 14% + 86% white (219.3): 177*.14 = 24.78 -> 244.08; 218*.14 = 30.52 -> 249.82; 253*.14 = 35.42 -> 254.72
        chk("hl_pale", p.hl_pale, [244.08, 249.82, 254.72, 1.0]);
        // hl_pale_2 = 28% + 72% white (183.6): 49.56 -> 233.16; 61.04 -> 244.64; 70.84 -> 254.44
        chk("hl_pale_2", p.hl_pale_2, [233.16, 244.64, 254.44, 1.0]);
        // hl_mid = 55% + 45% white (114.75): 97.35 -> 212.1; 119.9 -> 234.65; 139.15 -> 253.9
        chk("hl_mid", p.hl_mid, [212.1, 234.65, 253.9, 1.0]);
        chk("hl_tint", p.hl_tint, [177.0, 218.0, 253.0, 0.2]);
        chk("chat_sample_bg", p.chat_sample_bg, [177.0, 218.0, 253.0, 0.1]);
        // 구름색은 라이트와 같다.
        chk("cloud_mid", p.cloud_mid, [243.0, 248.0, 254.0, 1.0]); // #f3f8fe
        chk("cloud_low", p.cloud_low, [241.0, 248.0, 255.0, 1.0]); // #f1f8ff
        chk("cloud_glow", p.cloud_glow, [156.0, 201.0, 242.0, 1.0]); // #9cc9f2
        assert_eq!(p.cloud_glow_opacity, 0.5);
        chk("pill_bg", p.pill_bg, [243.0, 248.0, 254.0, 0.96]);
        chk("scrim_modal", p.scrim_modal, [54.0, 86.0, 105.0, 0.34]);
        assert_eq!(p.card_shadow, p.popup_shadow);
    }

    #[test]
    fn darkcloud_values() {
        let p = palette(Theme::Darkcloud);
        assert!(p.dark);
        // 16진수 해석: #101925 = (0x10, 0x19, 0x25) = (16, 25, 37)
        chk("sky", p.sky, [16.0, 25.0, 37.0, 1.0]);
        chk("surface", p.surface, [35.0, 49.0, 69.0, 1.0]); // #233145
        chk("on_accent", p.on_accent, [238.0, 245.0, 251.0, 1.0]); // #eef5fb
        chk("droplet", p.droplet, [39.0, 55.0, 76.0, 1.0]); // #27374c
        chk("entry", p.entry, [52.0, 74.0, 99.0, 1.0]); // #344a63
        chk("hl", p.hl, [77.0, 127.0, 171.0, 1.0]); // #4d7fab
        chk("hl_text", p.hl_text, [208.0, 223.0, 237.0, 1.0]); // #d0dfed
        chk("hl_soft", p.hl_soft, [59.0, 88.0, 120.0, 1.0]); // #3b5878 (명시값, color-mix 아님)
        chk("hl_dark", p.hl_dark, [99.0, 147.0, 190.0, 1.0]); // #6393be
        chk("hl_text_soft", p.hl_text_soft, [160.0, 180.0, 201.0, 1.0]); // #a0b4c9
        chk("hl_text_dark", p.hl_text_dark, [236.0, 243.0, 250.0, 1.0]); // #ecf3fa
        chk("hl_pale", p.hl_pale, [41.0, 58.0, 80.0, 1.0]); // #293a50
        chk("hl_pale_2", p.hl_pale_2, [52.0, 74.0, 99.0, 1.0]); // #344a63
        chk("hl_mid", p.hl_mid, [60.0, 83.0, 110.0, 1.0]); // #3c536e
        chk("hl_tint", p.hl_tint, [77.0, 127.0, 171.0, 48.0 / 255.0]); // #4d7fab30: 0x30 = 48
        chk("error_text", p.error_text, [243.0, 155.0, 155.0, 1.0]); // #f39b9b
        chk("cloud_top", p.cloud_top, [39.0, 55.0, 76.0, 1.0]); // 단색 #27374c
        chk("cloud_foot", p.cloud_foot, [39.0, 55.0, 76.0, 1.0]);
        chk("cloud_shadow_rgb", p.cloud_shadow_rgb, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(p.cloud_glow_opacity, 0.0);
        // 선택자 덮어쓰기로 정해지는 값
        chk("fab_bg", p.fab_bg, [39.0, 55.0, 76.0, 1.0]); // css L496 cloud-base
        chk("pill_bg", p.pill_bg, [35.0, 49.0, 69.0, 1.0]); // L443 surface
        assert_eq!(p.card_shadow.dy, 12.0);
        assert_eq!(p.card_shadow.blur, 38.0);
        chk("card_shadow", p.card_shadow.color, [0.0, 0.0, 0.0, 85.0 / 255.0]); // #0005 = 0x55/255
        chk("toggle_knob", p.toggle_knob, [160.0, 180.0, 201.0, 1.0]); // hl-text-soft
        chk("toggle_off", p.toggle_off_bg, [52.0, 74.0, 99.0, 1.0]); // hl-pale-2
        chk("greeting", p.greeting_color, [236.0, 243.0, 250.0, 1.0]); // hl-text-dark
        assert!(p.greeting_shadow.is_none());
        chk("home_idle_fg", p.home_idle_fg, [160.0, 180.0, 201.0, 1.0]);
        chk("chat_sample_bg", p.chat_sample_bg, [77.0, 127.0, 171.0, 0.1]);
        chk("member_offline", p.member_offline_name, [208.0, 223.0, 237.0, 0.5]);
        chk("switch_on_overlay", p.switch_on_overlay.unwrap_or(TRANSPARENT), [77.0, 127.0, 171.0, 0.6]);
        // 테마와 무관한 하드코딩 색은 그대로
        chk("scrim_settings", p.scrim_settings, [0.0, 0.0, 0.0, 0.255]);
        // 먹구름의 팝업 뒤는 푸른빛이 도는 색이 아니라 검정으로 어두워진다.
        chk("scrim_modal", p.scrim_modal, [0.0, 0.0, 0.0, 0.45]);
        chk("scrim_emoji", p.scrim_emoji, [0.0, 0.0, 0.0, 0.38]);
        chk("fab_mute_bg", p.fab_mute_bg, [250.0, 84.0, 98.0, 1.0]); // #fa5462
        assert_eq!(p.session_cloud_dy, 33.0);
    }

    #[test]
    fn override_table_is_populated() {
        assert!(DARK_THEME_OVERRIDES.len() >= 20);
        assert!(DARK_THEME_OVERRIDES.iter().any(|(sel, prop, _)| *sel == ".greeting" && *prop == "text-shadow"));
    }
}
