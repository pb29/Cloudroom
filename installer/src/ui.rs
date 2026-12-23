// 설치 창: 제목 표시줄 없는 투명한 창에 둥근 카드를 Direct2D로 직접 그린다. 크기의 단위는 DIP(96dpi 기준 픽셀)이다.
use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::Instant,
};
use windows::{
    core::{w, Result, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
            Input::KeyboardAndMouse::{ReleaseCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_RETURN, VK_SPACE},
            WindowsAndMessaging::*,
        },
    },
};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Install,
    Update,
    Uninstall,
}

/// 일하는 쪽이 창에 알리는 것.
pub enum Msg {
    Progress(f32),
    Done,
    /// 실패한 이유.
    Fail(String),
    Close,
}

/// 창이 일하는 쪽에 알리는 것.
pub enum Event {
    /// 창이 떴다.
    Ready,
    /// 설치나 제거 버튼을 눌렀다. 제거라면 설정 파일도 지울지.
    Start(bool),
    /// 설치가 끝난 뒤 [실행]을 눌렀다. 창은 곧 닫힌다.
    Launch,
}

/// 다른 스레드에서 창에 알린다.
#[derive(Clone)]
pub struct Notifier(Sender<Msg>, isize);

impl Notifier {
    pub fn send(&self, msg: Msg) {
        let _ = self.0.send(msg);
        let _ = unsafe { PostMessageW(Some(HWND(self.1 as _)), WM_APP, WPARAM(0), LPARAM(0)) };
    }
}

const WIDTH: f32 = 400.0;
/// 카드 둘레의 빈 곳. 그림자가 여기에 그려진다.
const MARGIN: f32 = 20.0;
const CARD: f32 = WIDTH - MARGIN * 2.0;
const PAD: f32 = 26.0;
const BUTTON_HEIGHT: f32 = 46.0;
const SUB_LINE: f32 = 22.0;
const FONTS: [PCWSTR; 3] = [w!("Apple SD Gothic Neo"), w!("NanumBarunGothic"), w!("Malgun Gothic")];

const HL: u32 = 0x66ccff;
const HL_DARK: u32 = 0x61c6fd;
const TRACK: u32 = 0xdeeefd;
const OPTION_HOVER: u32 = 0xbae4fe;
const MUTED: u32 = 0x8aa5b8;
const ERROR: u32 = 0xe07a7a;
const RUNNING: u32 = 0x3b7fae;

fn color(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    let channel = |shift: u32| (rgb >> shift & 0xff) as f32 / 255.0;
    D2D1_COLOR_F { r: channel(16), g: channel(8), b: channel(0), a: alpha }
}

fn mix(from: u32, to: u32, amount: f32) -> D2D1_COLOR_F {
    let (a, b) = (color(from, 1.0), color(to, 1.0));
    let blend = |x: f32, y: f32| x + (y - x) * amount;
    D2D1_COLOR_F { r: blend(a.r, b.r), g: blend(a.g, b.g), b: blend(a.b, b.b), a: 1.0 }
}

/// CSS의 `ease` (cubic-bezier(.25, .1, .25, 1)).
fn ease(x: f32) -> f32 {
    let bezier = |t: f32, a: f32, b: f32| 3.0 * a * t * (1.0 - t).powi(2) + 3.0 * b * t * t * (1.0 - t) + t.powi(3);
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..14 {
        let middle = (low + high) / 2.0;
        if bezier(middle, 0.25, 0.25) < x { low = middle } else { high = middle }
    }
    bezier(low, 0.1, 1.0)
}

/// 목표값으로 부드럽게 옮겨 가는 값.
struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    length: f32,
}

impl Tween {
    fn new(value: f32, milliseconds: f32) -> Self {
        Self { from: value, to: value, start: Instant::now(), length: milliseconds / 1000.0 }
    }

    fn ratio(&self) -> f32 {
        (self.start.elapsed().as_secs_f32() / self.length).min(1.0)
    }

    fn get(&self) -> f32 {
        self.from + (self.to - self.from) * ease(self.ratio())
    }

    fn set(&mut self, to: f32) {
        if self.to != to {
            *self = Self { from: self.get(), to, start: Instant::now(), length: self.length };
        }
    }

    fn moving(&self) -> bool {
        self.from != self.to && self.ratio() < 1.0
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Close,
    Option,
    Action,
}

struct View {
    mode: Mode,
    phase: Phase,
    error: String,
    delete_settings: bool,
    hovered: Option<Part>,
    appear: Tween,
    close: Tween,
    action: Tween,
    grow: Tween,
    option: Tween,
    checked: Tween,
    mark: Tween,
    progress: Tween,
}

impl View {
    fn new(mode: Mode) -> Self {
        let mut appear = Tween::new(0.0, 160.0);
        appear.set(1.0);
        let tween = |milliseconds| Tween::new(0.0, milliseconds);
        Self { mode, phase: Phase::Idle, error: String::new(), delete_settings: false, hovered: None, appear, close: tween(150.0), action: tween(150.0), grow: tween(140.0), option: tween(150.0), checked: tween(150.0), mark: tween(120.0), progress: tween(180.0) }
    }

    fn shows(&self, part: Part) -> bool {
        match part {
            Part::Close => self.phase != Phase::Running && self.mode != Mode::Update,
            Part::Option => self.phase == Phase::Idle && self.mode == Mode::Uninstall,
            Part::Action => self.mode != Mode::Update || matches!(self.phase, Phase::Running | Phase::Failed),
        }
    }

    /// 버튼의 글자.
    fn label(&self) -> &'static str {
        match (self.phase, self.mode) {
            (Phase::Idle, Mode::Uninstall) => "제거",
            (Phase::Idle, _) => "설치",
            (Phase::Running, Mode::Install) => "설치 중",
            (Phase::Running, Mode::Update) => "업데이트 중",
            (Phase::Running, Mode::Uninstall) => "제거 중",
            (Phase::Done, Mode::Install) => "실행",
            (Phase::Done, _) | (Phase::Failed, _) => "닫기",
        }
    }

    /// 제목 아래의 글자와 색.
    fn sub(&self) -> (&str, u32) {
        match (self.phase, self.mode) {
            (Phase::Done, Mode::Install) => ("설치 완료", HL),
            (Phase::Done, Mode::Update) => ("업데이트 완료", HL),
            (Phase::Done, Mode::Uninstall) => ("제거 완료", HL),
            (Phase::Failed, _) => (&self.error, ERROR),
            _ => ("", MUTED),
        }
    }

    fn hover(&mut self, part: Option<Part>) {
        self.hovered = part;
        let on = |wanted| if part == Some(wanted) { 1.0 } else { 0.0 };
        self.close.set(on(Part::Close));
        self.option.set(on(Part::Option));
        let action = if self.phase == Phase::Running { 0.0 } else { on(Part::Action) };
        self.action.set(action);
        self.grow.set(action);
    }

    fn moving(&self) -> bool {
        [&self.appear, &self.close, &self.action, &self.grow, &self.option, &self.checked, &self.mark, &self.progress].iter().any(|tween| tween.moving())
    }
}

/// 카드 안의 자리들. 카드 왼쪽 위가 원점이다.
struct Layout {
    sub: Vec<String>,
    option: f32,
    action: f32,
    height: f32,
}

impl Layout {
    fn part(&self, part: Part) -> D2D_RECT_F {
        match part {
            Part::Close => rect(CARD - 40.0, 10.0, 30.0, 30.0),
            Part::Option => rect(PAD, self.option, CARD - PAD * 2.0, SUB_LINE),
            Part::Action => rect(PAD, self.action, CARD - PAD * 2.0, BUTTON_HEIGHT),
        }
    }
}

fn rect(left: f32, top: f32, width: f32, height: f32) -> D2D_RECT_F {
    D2D_RECT_F { left, top, right: left + width, bottom: top + height }
}

fn rounded(rect: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }
}

/// 둥근 카드의 그림자(0 4px 16px)를 흐리게 만든 알파 값. 가우스 흐림은 가로와 세로로 나누어 한다.
fn shadow_pixels(width: usize, height: usize, scale: f32) -> Vec<u8> {
    let (left, top, right, bottom, radius) = (MARGIN * scale, (MARGIN + 4.0) * scale, (MARGIN + CARD) * scale, height as f32 - (MARGIN - 4.0) * scale, 14.0 * scale);
    let inside = |x: f32, y: f32| {
        let (dx, dy) = ((left + radius - x).max(x - right + radius).max(0.0), (top + radius - y).max(y - bottom + radius).max(0.0));
        (radius - dx.hypot(dy) + 0.5).clamp(0.0, 1.0)
    };
    let sigma = 8.0 * scale;
    let reach = (sigma * 3.0).ceil() as isize;
    let weights: Vec<f32> = (-reach..=reach).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let total: f32 = weights.iter().sum();
    let mask: Vec<f32> = (0..width * height).map(|i| inside((i % width) as f32 + 0.5, (i / width) as f32 + 0.5)).collect();
    // 카드가 창 끝에서 떨어져 있으므로 창 밖은 비어 있는 것으로 본다.
    let blur = |source: &[f32], length: usize, step: usize, position: &dyn Fn(usize) -> usize| -> Vec<f32> {
        (0..source.len()).map(|i| {
            let at = position(i) as isize;
            let sum: f32 = weights.iter().enumerate().map(|(k, weight)| { let offset = k as isize - reach; if (0..length as isize).contains(&(at + offset)) { weight * source[(i as isize + offset * step as isize) as usize] } else { 0.0 } }).sum();
            sum / total
        }).collect()
    };
    let across = blur(&mask, width, 1, &|i| i % width);
    let down = blur(&across, height, width, &|i| i / width);
    down.iter().flat_map(|alpha| { let a = alpha * 0.22; [170.0 * a, 120.0 * a, 46.0 * a, 255.0 * a].map(|channel| channel.round() as u8) }).collect()
}

/// 창의 그림을 메모리에 그린다.
struct Painter {
    d2d: ID2D1Factory,
    write: IDWriteFactory,
    font: PCWSTR,
    /// 글꼴의 (위로, 아래로) 뻗는 길이. 글자 크기 1을 기준으로 한다.
    metrics: (f32, f32),
    scale: f32,
    canvas: Option<Canvas>,
}

/// 창 크기만 한 그림. 크기나 배율이 바뀌면 새로 만든다.
struct Canvas {
    size: (i32, i32),
    scale: f32,
    dc: HDC,
    bitmap: HBITMAP,
    #[cfg_attr(not(test), allow(dead_code))]
    bits: *const u8,
    target: ID2D1DCRenderTarget,
    shadow: ID2D1Bitmap,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

impl Painter {
    fn new() -> Result<Self> {
        unsafe {
            let d2d = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut collection = None;
            write.GetSystemFontCollection(&mut collection, false)?;
            let collection = collection.ok_or_else(windows::core::Error::empty)?;
            let find = |name: PCWSTR| {
                let (mut index, mut exists) = (0, Default::default());
                collection.FindFamilyName(name, &mut index, &mut exists).ok().filter(|_| exists.as_bool()).map(|_| (name, index))
            };
            let (font, index) = FONTS.into_iter().find_map(find).unwrap_or((w!("Segoe UI"), 0));
            let mut metrics = Default::default();
            collection.GetFontFamily(index)?.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?.GetMetrics(&mut metrics);
            let unit = metrics.designUnitsPerEm as f32;
            Ok(Self { d2d, write, font, metrics: (metrics.ascent as f32 / unit, metrics.descent as f32 / unit), scale: 1.0, canvas: None })
        }
    }

    /// 줄 높이 `line`의 한가운데에 놓이는 굵은 글자 한 줄. CSS의 줄 상자와 같은 자리에 놓는다.
    fn text(&self, text: &str, size: f32, line: f32, width: f32, spacing: f32, snap: fn(f32) -> f32) -> Result<IDWriteTextLayout> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.write.CreateTextFormat(self.font, None, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("ko-kr"))?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            // 실제 픽셀에 맞춘다. 반 픽셀이 남으면 `snap`대로 줄 글은 내리고 가운데에 놓은 글은 반올림한다.
            let pixels = |length: f32| (length * self.scale).round();
            let baseline = snap((pixels(line) + pixels(self.metrics.0 * size) - pixels(self.metrics.1 * size)) / 2.0) / self.scale;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, baseline)?;
            let layout = self.write.CreateTextLayout(&wide, &format, width, line)?;
            if spacing != 0.0 {
                use windows::core::Interface;
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, spacing, 0.0, DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 })?;
            }
            Ok(layout)
        }
    }

    fn text_width(&self, text: &str, size: f32) -> f32 {
        let mut metrics = Default::default();
        let _ = self.text(text, size, size, 0.0, 0.0, f32::round).and_then(|layout| unsafe { layout.GetMetrics(&mut metrics) });
        metrics.widthIncludingTrailingWhitespace
    }

    fn layout(&self, view: &View) -> Layout {
        // 낱말 가운데서 끊지 않고 띄어쓰기에서만 줄을 바꾼다.
        let mut sub: Vec<String> = Vec::new();
        for line in view.sub().0.split('\n') {
            sub.push(String::new());
            for word in line.split(' ') {
                let current = sub.last_mut().unwrap();
                let joined = if current.is_empty() { word.to_owned() } else { format!("{current} {word}") };
                if !current.is_empty() && self.text_width(&joined, 16.0) > CARD - PAD * 2.0 { sub.push(word.to_owned()) } else { *current = joined }
            }
        }
        let after = 30.0 + 38.0 + 6.0 + SUB_LINE * sub.len() as f32;
        let option = after + 16.0;
        let action = if view.shows(Part::Option) { option + SUB_LINE + 18.0 } else { after + 22.0 };
        let height = action + PAD + if view.shows(Part::Action) { BUTTON_HEIGHT } else { 0.0 };
        Layout { sub, option, action, height }
    }

    /// `height`(DIP) 높이의 창 그림을 준비한다.
    fn canvas(&mut self, height: f32, scale: f32) -> Result<&Canvas> {
        let size = ((WIDTH * scale).round() as i32, (height * scale).round() as i32);
        if self.canvas.as_ref().is_none_or(|canvas| canvas.size != size || canvas.scale != scale) {
            self.canvas = None;
            unsafe {
                let dc = CreateCompatibleDC(None);
                let header = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: size.0, biHeight: -size.1, biPlanes: 1, biBitCount: 32, ..Default::default() };
                let mut bits = std::ptr::null_mut();
                let bitmap = CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0)?;
                SelectObject(dc, bitmap.into());
                let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
                let target = self.d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES { pixelFormat: format, ..Default::default() })?;
                target.BindDC(dc, &RECT { left: 0, top: 0, right: size.0, bottom: size.1 })?;
                target.SetDpi(96.0 * scale, 96.0 * scale);
                target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                let pixels = shadow_pixels(size.0 as usize, size.1 as usize, scale);
                let properties = D2D1_BITMAP_PROPERTIES { pixelFormat: format, dpiX: 96.0 * scale, dpiY: 96.0 * scale };
                let shadow = target.CreateBitmap(D2D_SIZE_U { width: size.0 as u32, height: size.1 as u32 }, Some(pixels.as_ptr().cast()), size.0 as u32 * 4, &properties)?;
                self.canvas = Some(Canvas { size, scale, dc, bitmap, bits: bits.cast(), target, shadow });
            }
        }
        Ok(self.canvas.as_ref().unwrap())
    }

    fn draw(&mut self, view: &View, scale: f32) -> Result<&Canvas> {
        self.scale = scale;
        let layout = self.layout(view);
        self.canvas(layout.height + MARGIN * 2.0, scale)?;
        let canvas = self.canvas.as_ref().unwrap();
        let target = &canvas.target;
        let brush = |color: D2D1_COLOR_F| unsafe { target.CreateSolidColorBrush(&color, None) };
        let place = |x: f32, y: f32| unsafe { target.SetTransform(&Matrix3x2::translation(x, y)) };
        let write = |text: &IDWriteTextLayout, x: f32, y: f32, color: D2D1_COLOR_F| -> Result<()> { unsafe { target.DrawTextLayout(Vector2 { X: x, Y: y }, text, &brush(color)?, D2D1_DRAW_TEXT_OPTIONS_NONE) }; Ok(()) };
        unsafe {
            let round = self.d2d.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 1.0, ..Default::default() }, None)?;
            let line = |points: &[(f32, f32)], width: f32, color: D2D1_COLOR_F| -> Result<()> {
                let brush = brush(color)?;
                for pair in points.windows(2) {
                    target.DrawLine(Vector2 { X: pair[0].0, Y: pair[0].1 }, Vector2 { X: pair[1].0, Y: pair[1].1 }, &brush, width, &round);
                }
                Ok(())
            };
            target.BeginDraw();
            target.Clear(None);
            let offset = 6.0 * (1.0 - view.appear.get());
            place(0.0, offset);
            target.DrawBitmap(&canvas.shadow, None, 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            place(MARGIN, MARGIN + offset);
            target.FillRoundedRectangle(&rounded(rect(0.0, 0.0, CARD, layout.height), 14.0), &brush(color(0xffffff, 1.0))?);

            write(&self.text("Cloudroom", 30.0, 38.0, CARD, 0.3, f32::floor)?, 0.0, 30.0, color(HL, 1.0))?;
            for (index, text) in layout.sub.iter().enumerate() {
                write(&self.text(text, 16.0, SUB_LINE, CARD, 0.0, f32::floor)?, 0.0, 74.0 + SUB_LINE * index as f32, color(view.sub().1, 1.0))?;
            }

            if view.shows(Part::Close) {
                let area = layout.part(Part::Close);
                let (x, y) = (area.left + 8.0, area.top + 8.0);
                target.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x + 7.0, Y: y + 7.0 }, radiusX: 15.0, radiusY: 15.0 }, &brush(color(TRACK, view.close.get()))?);
                let ink = mix(MUTED, HL, view.close.get());
                line(&[(x + 2.0, y + 2.0), (x + 12.0, y + 12.0)], 2.4, ink)?;
                line(&[(x + 12.0, y + 2.0), (x + 2.0, y + 12.0)], 2.4, ink)?;
            }
            if view.shows(Part::Option) {
                let text = "설정 파일 삭제";
                let width = self.text_width(text, 16.0);
                let left = (CARD - 32.0 - width) / 2.0;
                let idle = mix(TRACK, OPTION_HOVER, view.option.get());
                let on = mix(HL, HL_DARK, view.option.get());
                let checked = view.checked.get();
                let fill = D2D1_COLOR_F { r: idle.r + (on.r - idle.r) * checked, g: idle.g + (on.g - idle.g) * checked, b: idle.b + (on.b - idle.b) * checked, a: 1.0 };
                target.FillRoundedRectangle(&rounded(rect(left, layout.option, SUB_LINE, SUB_LINE), 7.0), &brush(fill)?);
                let (x, y) = (left + 4.0, layout.option + 4.0);
                line(&[(x + 2.5, y + 7.5), (x + 5.5, y + 10.5), (x + 11.5, y + 3.5)], 3.0, color(0xffffff, view.mark.get()))?;
                write(&self.text(text, 16.0, SUB_LINE, width, 0.0, f32::round)?, left + 32.0, layout.option, color(HL, 1.0))?;
            }
            if view.shows(Part::Action) {
                let area = layout.part(Part::Action);
                let width = area.right - area.left;
                let grow = 1.0 + 0.02 * view.grow.get();
                let (x, y) = (MARGIN + area.left - width * (grow - 1.0) / 2.0, MARGIN + offset + area.top - BUTTON_HEIGHT * (grow - 1.0) / 2.0);
                target.SetTransform(&Matrix3x2 { M11: grow, M12: 0.0, M21: 0.0, M22: grow, M31: x, M32: y });
                let shape = rounded(rect(0.0, 0.0, width, BUTTON_HEIGHT), 12.0);
                let label = self.text(view.label(), 18.0, BUTTON_HEIGHT, width, 0.0, f32::round)?;
                if view.phase == Phase::Running {
                    target.FillRoundedRectangle(&shape, &brush(color(TRACK, 1.0))?);
                    write(&label, 0.0, 0.0, color(RUNNING, 1.0))?;
                    // 채워진 만큼만 진한 바탕과 흰 글자를 덧그린다.
                    target.PushAxisAlignedClip(&rect(0.0, 0.0, width * view.progress.get() / 100.0, BUTTON_HEIGHT), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    target.FillRoundedRectangle(&shape, &brush(color(HL, 1.0))?);
                    write(&label, 0.0, 0.0, color(0xffffff, 1.0))?;
                    target.PopAxisAlignedClip();
                } else {
                    target.FillRoundedRectangle(&shape, &brush(mix(HL, HL_DARK, view.action.get()))?);
                    write(&label, 0.0, 0.0, color(0xffffff, 1.0))?;
                }
            }
            target.EndDraw(None, None)?;
        }
        Ok(canvas)
    }
}

struct Window<'a> {
    painter: Painter,
    view: View,
    inbox: Receiver<Msg>,
    notifier: Notifier,
    handler: &'a mut dyn FnMut(Event, &Notifier),
}

const TIMER: usize = 1;

impl Window<'_> {
    fn hwnd(&self) -> HWND {
        HWND(self.notifier.1 as _)
    }

    /// 다시 그려 창에 올린다. 움직이는 것이 있으면 다음 장면도 예약한다.
    fn paint(&mut self) {
        let hwnd = self.hwnd();
        let scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
        // 그리는 사이에 끝나는 움직임도 마지막 장면까지 그리도록 먼저 본다.
        let moving = self.view.moving();
        let alpha = (self.view.appear.get() * 255.0).round() as u8;
        let Ok(canvas) = self.painter.draw(&self.view, scale) else { return };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        let size = SIZE { cx: canvas.size.0, cy: canvas.size.1 };
        unsafe {
            let _ = UpdateLayeredWindow(hwnd, None, None, Some(&size), Some(canvas.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
            if moving {
                SetTimer(Some(hwnd), TIMER, 10, None);
            } else {
                let _ = KillTimer(Some(hwnd), TIMER);
            }
        }
    }

    /// 창 안의 위치(픽셀)에 있는 것. 카드 밖이면 바깥쪽 `None`.
    fn part_at(&self, position: LPARAM) -> Option<Option<Part>> {
        let scale = self.painter.canvas.as_ref()?.scale;
        let at = |shift: u32| (position.0 >> shift) as i16 as f32 / scale - MARGIN;
        let (x, y) = (at(0), at(16));
        let layout = self.painter.layout(&self.view);
        let inside = |area: D2D_RECT_F| x >= area.left && x < area.right && y >= area.top && y < area.bottom;
        inside(rect(0.0, 0.0, CARD, layout.height)).then(|| [Part::Close, Part::Option, Part::Action].into_iter().find(|&part| self.view.shows(part) && inside(layout.part(part))))
    }

    fn close(&self) {
        // 일하는 도중에는 닫지 않는다.
        if self.view.phase != Phase::Running {
            let _ = unsafe { DestroyWindow(self.hwnd()) };
        }
    }

    fn press(&mut self, part: Part) {
        match part {
            Part::Close => return self.close(),
            Part::Option => {
                self.view.delete_settings ^= true;
                let on = if self.view.delete_settings { 1.0 } else { 0.0 };
                self.view.checked.set(on);
                self.view.mark.set(on);
            }
            Part::Action => match self.view.phase {
                Phase::Idle => {
                    self.view.phase = Phase::Running;
                    (self.handler)(Event::Start(self.view.delete_settings), &self.notifier);
                }
                Phase::Running => {}
                Phase::Done if self.view.mode == Mode::Install => {
                    (self.handler)(Event::Launch, &self.notifier);
                    return self.close();
                }
                Phase::Done | Phase::Failed => return self.close(),
            },
        }
        self.view.hover(self.view.hovered);
        self.paint();
    }

    fn receive(&mut self) {
        while let Ok(msg) = self.inbox.try_recv() {
            match msg {
                Msg::Progress(percent) => {
                    self.view.phase = Phase::Running;
                    self.view.progress.set(percent.clamp(0.0, 100.0));
                }
                Msg::Done => self.view.phase = Phase::Done,
                Msg::Fail(message) => (self.view.phase, self.view.error) = (Phase::Failed, message),
                Msg::Close => {
                    let _ = unsafe { DestroyWindow(self.hwnd()) };
                    return;
                }
            }
        }
        self.view.hover(self.view.hovered.filter(|&part| self.view.shows(part)));
        self.paint();
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        let window = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Window;
        // 끌어서 옮기는 동안에는 안쪽 메시지 루프가 이 함수를 다시 부른다. 그때 `window`를 빌리고 있지 않도록 끌기는 먼저 따로 처리한다.
        if window.is_null() {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        if message == WM_LBUTTONDOWN && (*window).part_at(lparam) == Some(None) {
            let _ = ReleaseCapture();
            return DefWindowProcW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
        }
        match message {
            WM_APP => (*window).receive(),
            WM_TIMER => (*window).paint(),
            WM_MOUSEMOVE => {
                let part = (*window).part_at(lparam).flatten();
                if part != (*window).view.hovered {
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 });
                    (*window).view.hover(part);
                    (*window).paint();
                }
                let running = (*window).view.phase == Phase::Running;
                let _ = SetCursor(LoadCursorW(None, if part.is_some() && !running { IDC_HAND } else { IDC_ARROW }).ok());
            }
            0x02A3 /* WM_MOUSELEAVE */ => {
                (*window).view.hover(None);
                (*window).paint();
            }
            WM_LBUTTONDOWN => {
                if let Some(Some(part)) = (*window).part_at(lparam) {
                    PRESSED.set(Some(part));
                }
            }
            WM_LBUTTONUP => {
                let pressed = PRESSED.take();
                if let Some(part) = pressed.filter(|_| (*window).part_at(lparam).flatten() == pressed) {
                    (*window).press(part);
                }
            }
            WM_KEYDOWN => match (VIRTUAL_KEY(wparam.0 as u16), &(*window).view) {
                (VK_SPACE, view) if view.shows(Part::Option) => (*window).press(Part::Option),
                // 제거는 실수로 시작하지 않게 버튼을 눌러야만 한다.
                (VK_RETURN, view) if view.shows(Part::Action) && !view.shows(Part::Option) => (*window).press(Part::Action),
                _ => {}
            },
            WM_DPICHANGED => {
                let place = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, place.left, place.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                (*window).paint();
            }
            WM_CLOSE => (*window).close(),
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, message, wparam, lparam),
        }
        LRESULT(0)
    }
}

thread_local!(static PRESSED: std::cell::Cell<Option<Part>> = const { std::cell::Cell::new(None) });

/// 창을 띄우고 닫힐 때까지 기다린다.
pub fn run(mode: Mode, handler: &mut dyn FnMut(Event, &Notifier)) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        // 실행 파일에 넣은 아이콘(리소스 1번)을 작업 표시줄 등에 쓴다.
        let icon = LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default();
        let class = w!("CloudroomSetup");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: instance.into(), lpszClassName: class, hIcon: icon, ..Default::default() });
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, class, w!("Cloudroom"), WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX, 0, 0, 1, 1, None, None, Some(instance.into()), None)?;
        let (sender, inbox) = mpsc::channel();
        let mut window = Window { painter: Painter::new()?, view: View::new(mode), inbox, notifier: Notifier(sender, hwnd.0 as isize), handler };
        window.paint();
        if let Some(canvas) = &window.painter.canvas {
            // 주 모니터의 가운데.
            let (x, y) = ((GetSystemMetrics(SM_CXSCREEN) - canvas.size.0) / 2, (GetSystemMetrics(SM_CYSCREEN) - canvas.size.1) / 2);
            let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
        }
        // 첫 그림은 준비할 것이 많아 오래 걸리므로, 나타나는 움직임은 준비가 끝난 지금부터 센다.
        window.view.appear.start = Instant::now();
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut window as *mut Window as isize);
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        (window.handler)(Event::Ready, &window.notifier);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settled(mode: Mode, phase: Phase, progress: f32, error: &str, delete: bool) -> View {
        let mut view = View::new(mode);
        let on = if delete { 1.0 } else { 0.0 };
        (view.phase, view.error, view.appear, view.progress, view.checked, view.mark) = (phase, error.into(), Tween::new(1.0, 1.0), Tween::new(progress, 1.0), Tween::new(on, 1.0), Tween::new(on, 1.0));
        view
    }

    #[test]
    fn the_buttons_follow_the_mode_and_phase() {
        let shows = |mode, phase| { let view = settled(mode, phase, 0.0, "", false); [Part::Close, Part::Option, Part::Action].map(|part| view.shows(part)) };
        assert_eq!(shows(Mode::Install, Phase::Idle), [true, false, true]);
        assert_eq!(shows(Mode::Install, Phase::Running), [false, false, true]);
        assert_eq!(shows(Mode::Update, Phase::Idle), [false, false, false]);
        // 업데이트가 실패하고 앱을 다시 켜지 않는 경우에도 창을 닫을 수 있어야 한다.
        assert_eq!(shows(Mode::Update, Phase::Failed), [false, false, true]);
        assert_eq!(shows(Mode::Uninstall, Phase::Idle), [true, true, true]);
        assert_eq!(shows(Mode::Uninstall, Phase::Done), [true, false, true]);
    }

    #[test]
    fn long_messages_break_between_words_and_make_the_card_taller() {
        let painter = Painter::new().unwrap();
        let short = painter.layout(&settled(Mode::Install, Phase::Idle, 0.0, "", false));
        let long = painter.layout(&settled(Mode::Install, Phase::Failed, 0.0, "설치하지 못했습니다. 이전 버전은 그대로 유지됩니다.\n실행 중인 Cloudroom을 닫고 다시 시도해 주세요.", false));
        assert!(long.sub.len() >= 2 && long.sub.iter().all(|line| painter.text_width(line, 16.0) <= CARD - PAD * 2.0));
        assert_eq!(long.height - short.height, SUB_LINE * (long.sub.len() - 1) as f32);
    }

    #[test]
    fn ease_starts_and_ends_exactly_and_only_rises() {
        assert!(ease(0.0) < 0.001 && ease(1.0) > 0.999);
        assert!((0..100).all(|i| ease(i as f32 / 100.0) <= ease((i + 1) as f32 / 100.0)));
    }

    /// 화면을 그림으로 남긴다. `CLOUDROOM_UI_OUT=<폴더>`를 주고 `--ignored`로 돌린다. (<이름>_<배율>_<너비>x<높이>.bgra)
    #[test]
    #[ignore]
    fn write_pictures() {
        let out = std::path::PathBuf::from(std::env::var("CLOUDROOM_UI_OUT").unwrap());
        let fail = "설치하지 못했습니다. 이전 버전은 그대로 유지됩니다.\n실행 중인 Cloudroom을 닫고 다시 시도해 주세요.";
        let mut painter = Painter::new().unwrap();
        for (name, view) in [
            ("install_idle", settled(Mode::Install, Phase::Idle, 0.0, "", false)),
            ("install_run", settled(Mode::Install, Phase::Running, 42.0, "", false)),
            ("install_done", settled(Mode::Install, Phase::Done, 0.0, "", false)),
            ("install_fail", settled(Mode::Install, Phase::Failed, 0.0, fail, false)),
            ("update_idle", settled(Mode::Update, Phase::Idle, 0.0, "", false)),
            ("update_run", settled(Mode::Update, Phase::Running, 73.5, "", false)),
            ("update_done", settled(Mode::Update, Phase::Done, 0.0, "", false)),
            ("uninstall_idle", settled(Mode::Uninstall, Phase::Idle, 0.0, "", false)),
            ("uninstall_on", settled(Mode::Uninstall, Phase::Idle, 0.0, "", true)),
            ("uninstall_done", settled(Mode::Uninstall, Phase::Done, 0.0, "", false)),
            ("uninstall_fatal", settled(Mode::Uninstall, Phase::Failed, 0.0, "설치 정보를 찾지 못했습니다.", false)),
        ] {
            for scale in [1.0, 1.5] {
                let canvas = painter.draw(&view, scale).unwrap();
                let pixels = unsafe { std::slice::from_raw_parts(canvas.bits, (canvas.size.0 * canvas.size.1 * 4) as usize) };
                std::fs::write(out.join(format!("{name}_{scale}_{}x{}.bgra", canvas.size.0, canvas.size.1)), pixels).unwrap();
            }
        }
    }
}
