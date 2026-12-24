//! Cloudroom 웹 UI(main.js / style.css)의 배치 계산을 순수 Rust로 옮긴 모듈.
//
// 단위 약속: "설계 좌표"는 951x692 스테이지 안의 px, "창 좌표"는 창 왼쪽 위가 원점인 화면 px.
// 모든 상수 옆의 `main.js Lnnn` / `css Lnnn`은 원본 줄 번호다.

// ---------------------------------------------------------------------------
// 스테이지
// ---------------------------------------------------------------------------

/// 설계 폭. main.js L10.
pub const W: f32 = 951.0;
/// 설계 높이. main.js L11.
pub const H: f32 = 692.0;

/// 사각형(좌표계는 문맥에 따른다).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// 왼쪽.
    pub x: f32,
    /// 위쪽.
    pub y: f32,
    /// 폭.
    pub w: f32,
    /// 높이.
    pub h: f32,
}

impl Rect {
    /// 오른쪽 가장자리.
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    /// 아래쪽 가장자리.
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// 무대가 창을 빈틈없이 덮는 배율의 한계(창 폭 1600px). 이보다 큰 창에서는 구름이 가장자리에서 떨어지기 시작한다.
const COVER_MAX: f32 = 1600.0 / W;
/// 다 떨어진 구름과 창 가장자리 사이의 여백(설계 px).
const CLOUD_MARGIN: f32 = 12.0;
/// 홈과 입력 화면의 구름 두 개를 감싸는 상자.
pub const HOME_CLOUD_RECT: Rect = Rect { x: -50.0, y: 109.0, w: 1040.0, h: 628.0 };
/// 세션 구름을 감싸는 상자.
pub const SESSION_CLOUD_BOUNDS: Rect = Rect { x: -30.0, y: -57.0, w: 1075.0, h: 675.0 };

/// 스테이지의 창 배율(--scale, --k)과 설계 원점의 창 좌표.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    /// 창 배율 k.
    pub k: f32,
    /// 설계 (0,0)의 창 x.
    pub ox: f32,
    /// 설계 (0,0)의 창 y.
    pub oy: f32,
    /// 무대가 놓이는 창 영역.
    pub view: Rect,
}

impl Stage {
    /// 창 배율과, 구름이 가장자리에서 떨어진 정도(0~1). 화면마다 글씨 크기가 달라지지 않게 구름과 상관없이 정한다.
    ///
    /// 창을 덮는 배율(main.js L350)로 커지다가 `COVER_MAX`에서 멈추고, 구름이 다 들어올 만큼 창이 커지면 다시 함께 커진다.
    pub fn scale(win_w: f32, win_h: f32) -> (f32, f32) {
        let (w, h) = (win_w.max(1.0), win_h.max(1.0));
        let cover = (w / W).max(h / H);
        // 가장 큰 설정 구름이 여백까지 다 들어오는 배율. 늘 cover보다 작다.
        let contain = (w / (SETTINGS_CLOUD_RECT.w + CLOUD_MARGIN * 2.0)).min(h / (SETTINGS_CLOUD_RECT.h + CLOUD_MARGIN * 2.0));
        let k = cover.min(contain.max(COVER_MAX));
        (k, (cover - k) / (cover - contain))
    }

    /// 창에 스테이지를 맞춘다. 0 이하의 창 크기는 1px로 본다(JS에는 없는 안전장치).
    /// 창 가운데에는 설계 중심이 놓이고, 구름이 떨어질수록 `cloud`의 중심으로 옮겨 간다.
    pub fn fit(win_w: f32, win_h: f32, cloud: Rect) -> Self {
        let (k, loose) = Self::scale(win_w, win_h);
        let toward = |from: f32, to: f32| from + (to - from) * loose;
        Self::centered(win_w, win_h, k, (toward(W / 2.0, cloud.x + cloud.w / 2.0), toward(H / 2.0, cloud.y + cloud.h / 2.0)))
    }

    /// 설계 좌표 `center`가 창 가운데에 오도록 k배로 놓는다.
    fn centered(win_w: f32, win_h: f32, k: f32, center: (f32, f32)) -> Self {
        let view = Rect { x: 0.0, y: 0.0, w: win_w.max(1.0), h: win_h.max(1.0) };
        Self { k, ox: view.w / 2.0 - center.0 * k, oy: view.h / 2.0 - center.1 * k, view }
    }

    /// 무대가 놓인 영역째 아래로 내린다.
    pub fn moved_down(mut self, dy: f32) -> Self {
        self.oy += dy;
        self.view.y += dy;
        self
    }

    /// 설계 x를 창 x로.
    pub fn x(&self, x: f32) -> f32 {
        self.ox + x * self.k
    }
    /// 설계 y를 창 y로.
    pub fn y(&self, y: f32) -> f32 {
        self.oy + y * self.k
    }
    /// 잘리고 남아 창에 실제로 보이는 설계 좌표 범위. main.js L368-373 (visLeft/visRight/visTop/visBottom).
    pub fn visible_design_rect(&self) -> Rect {
        let v = self.view;
        Rect { x: (v.x - self.ox) / self.k, y: (v.y - self.oy) / self.k, w: v.w / self.k, h: v.h / self.k }
    }
}

// ---------------------------------------------------------------------------
// 세션 화면 배치 (layoutSession)
// ---------------------------------------------------------------------------

/// 세션 구름을 아래로 내린 거리(px). main.js L763, css L4 `--session-cloud-dy`.
pub const SESSION_CLOUD_DY: f32 = 33.0;
/// 채팅 켜짐 시 멤버 목록이 기준보다 왼쪽으로 더 쓰는 폭(화면 px). main.js L363.
pub const MEMBERS_LEFT_EXTRA: f32 = 16.0;
/// 기준 자리에서 채팅 시작까지의 거리(화면 px). main.js L364.
pub const MEMBERS_CHAT_OFFSET: f32 = 219.0;
/// 채팅 패널의 최소 폭(화면 px). main.js L365.
pub const CHAT_MIN_WIDTH: f32 = 250.0;
/// 멤버 줄 수 상한(세로 가운데 정렬이 풀리는 줄). main.js L824.
pub const MEMBER_ROWS_CAP: u32 = 8;

/// 영역 위쪽의 설계 기본값 74. main.js L374.
pub const AREA_TOP_BASE: f32 = 74.0;
/// 보이는 위쪽 가장자리에서 띄우는 여백. main.js L374 `visTop + 20`.
pub const AREA_TOP_INSET: f32 = 20.0;
/// 영역 아래쪽의 설계 기본값 537. main.js L375.
pub const AREA_BOTTOM_BASE: f32 = 537.0;
/// 보이는 아래쪽 가장자리에서 띄우는 여백(화면 px). main.js L375 `visBottom - 74 / k`.
pub const AREA_BOTTOM_INSET: f32 = 74.0;
/// 영역 최소 높이(화면 px). main.js L375 `top + 140 / k`.
pub const AREA_MIN_HEIGHT: f32 = 140.0;
/// 영역 왼쪽의 설계 기본값 190. main.js L376.
pub const AREA_LEFT_BASE: f32 = 190.0;
/// 보이는 좌우 가장자리에서 띄우는 여백. main.js L376-377 `visLeft + 20`, `visRight - 20`.
pub const AREA_SIDE_INSET: f32 = 20.0;
/// 영역 오른쪽의 설계 기본값 825. main.js L377.
pub const AREA_RIGHT_BASE: f32 = 825.0;
/// 채팅 꺼짐 2열 목록의 오른쪽 기준 상한. main.js L382 `Math.min(762, right)`.
pub const MEMBERS_TWO_COL_RIGHT_CAP: f32 = 762.0;
/// 2열 목록 가운데 정렬에서 빼는 값(화면 px). main.js L382 `- 286 / k`.
pub const MEMBERS_TWO_COL_HALF: f32 = 286.0;
/// 채팅 패널이 멤버 영역보다 아래로 내려가는 거리. main.js L383 `top + 7`.
pub const CHAT_TOP_EXTRA: f32 = 7.0;

/// 2열 멤버 영역 폭(화면 px). css L333.
pub const MEMBERS_AREA_WIDTH: f32 = 572.0;
/// 1열(채팅 켜짐) 멤버 영역 폭(화면 px). css L334.
pub const MEMBERS_AREA_SINGLE_WIDTH: f32 = 227.0;
/// 멤버 열 폭(화면 px). css L101 `repeat(2, 274px)`.
pub const MEMBER_COL_WIDTH: f32 = 274.0;
/// 멤버 열 사이 간격. css L101.
pub const MEMBER_COL_GAP: f32 = 24.0;
/// 멤버 한 줄 높이(grid-auto-rows). css L101.
pub const MEMBER_ROW_HEIGHT: f32 = 49.0;
/// 멤버 목록 아래 여백. css L101 padding 셋째 값.
pub const MEMBERS_PAD_BOTTOM: f32 = 36.0;
/// 멤버 카드 높이(위아래 margin 1px 별도). css L104.
pub const MEMBER_CARD_HEIGHT: f32 = 47.0;
/// 채팅 입력창 기본 높이. css L338 `--input-h`, main.js L188 CHAT_INPUT_MIN.
pub const CHAT_INPUT_HEIGHT: f32 = 42.0;
/// 채팅 목록과 입력창 사이 간격. css L339 `calc(100% - 10px - input - row)`.
pub const CHAT_AREA_INPUT_GAP: f32 = 10.0;
/// 채팅 메시지 크기 설정의 최소(%). main.js L30.
pub const CHAT_SCALE_MIN: f32 = 80.0;
/// 채팅 메시지 크기 설정의 최대(%). main.js L31.
pub const CHAT_SCALE_MAX: f32 = 150.0;

/// 저장된 채팅 글자 배율(%)을 고를 수 있는 범위 안으로. 0은 정하지 않은 것이라 100이다 (chatScalePercent, main.js L344).
pub fn chat_percent(saved: u32) -> f32 {
    if saved == 0 { 100.0 } else { (saved as f32).clamp(CHAT_SCALE_MIN, CHAT_SCALE_MAX) }
}

/// 채팅 글자 배율을 곱할 값으로.
pub fn chat_zoom(saved: u32) -> f32 {
    chat_percent(saved) / 100.0
}

/// layoutSession이 `#app`에 쓰는 CSS 변수들. 이름 뒤 괄호는 CSS 변수와 단위.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SessionLayout {
    /// 창 배율 `--k`.
    pub k: f32,
    /// `--m-top` (설계 px). main.js L379.
    pub m_top: f32,
    /// `--m-ih` (화면 px, 요소 안 좌표). main.js L380.
    pub m_ih: f32,
    /// `--m-left-single` (설계 px). main.js L381.
    pub m_left_single: f32,
    /// `--m-left` (설계 px). main.js L382.
    pub m_left: f32,
    /// `--c-top` (설계 px). main.js L383.
    pub c_top: f32,
    /// `--c-ih` (화면 px). main.js L384.
    pub c_ih: f32,
    /// `--c-left` (설계 px). main.js L385.
    pub c_left: f32,
    /// `--c-iw` (화면 px). main.js L386.
    pub c_iw: f32,
}

impl SessionLayout {
    /// 무대 자리로 layoutSession의 모든 변수를 계산한다. main.js L366-386.
    pub fn compute(stage: &Stage) -> Self {
        let k = stage.k;
        let vis = stage.visible_design_rect();
        let (vis_left, vis_right) = (vis.x, vis.right());
        let (vis_top, vis_bottom) = (vis.y, vis.bottom());
        let top = (AREA_TOP_BASE + SESSION_CLOUD_DY).max(vis_top + AREA_TOP_INSET);
        let bottom = (top + AREA_MIN_HEIGHT / k)
            .max((AREA_BOTTOM_BASE + SESSION_CLOUD_DY).min(vis_bottom - AREA_BOTTOM_INSET / k));
        let left = AREA_LEFT_BASE.max(vis_left + AREA_SIDE_INSET);
        let right = (left + (MEMBERS_CHAT_OFFSET + CHAT_MIN_WIDTH) / k)
            .max(AREA_RIGHT_BASE.min(vis_right - AREA_SIDE_INSET));
        Self {
            k,
            m_top: top,
            m_ih: (bottom - top) * k,
            m_left_single: left - MEMBERS_LEFT_EXTRA / k,
            m_left: (left + MEMBERS_TWO_COL_RIGHT_CAP.min(right)) / 2.0 - MEMBERS_TWO_COL_HALF / k,
            c_top: top + CHAT_TOP_EXTRA,
            c_ih: (bottom - top - CHAT_TOP_EXTRA) * k,
            c_left: left + MEMBERS_CHAT_OFFSET / k,
            c_iw: CHAT_MIN_WIDTH.max((right - left) * k - MEMBERS_CHAT_OFFSET),
        }
    }

    /// 채팅 꺼짐 2열 멤버 영역의 최종 창 사각형.
    //
    // css L333: 요소는 폭 572 x 높이 `--m-ih`로 만든 뒤 `scale(1/k)`(원점 좌상단)로 줄이고,
    // 스테이지가 다시 k배 키우므로 화면 크기는 572 x m_ih 그대로다. 위치만 스테이지 좌표 변환을 받는다.
    pub fn members_rect(&self, stage: &Stage) -> Rect {
        Rect { x: stage.x(self.m_left), y: stage.y(self.m_top), w: MEMBERS_AREA_WIDTH, h: self.m_ih }
    }

    /// 채팅 켜짐 1열 멤버 영역의 최종 창 사각형. css L334: 폭 227.
    pub fn members_rect_single(&self, stage: &Stage) -> Rect {
        Rect { x: stage.x(self.m_left_single), y: stage.y(self.m_top), w: MEMBERS_AREA_SINGLE_WIDTH, h: self.m_ih }
    }

    /// 채팅 패널의 최종 창 사각형. css L338: 폭 `--c-iw`, 높이 `--c-ih`를 1/k로 줄여 그린다.
    pub fn chat_rect(&self, stage: &Stage) -> Rect {
        Rect { x: stage.x(self.c_left), y: stage.y(self.c_top), w: self.c_iw, h: self.c_ih }
    }
}

/// 멤버 목록의 세로 위치를 정하는 줄 수. main.js L827.
pub fn member_rows(member_count: u32, chat: bool) -> u32 {
    let raw = if chat { member_count } else { member_count.div_ceil(2) };
    raw.clamp(1, MEMBER_ROWS_CAP)
}

/// 멤버 목록 위쪽 padding(화면 px). css L101 `(m-ih - rows*49)/2`, 음수는 0으로 잘린다.
pub fn members_pad_top(m_ih: f32, rows: u32) -> f32 {
    ((m_ih - rows as f32 * MEMBER_ROW_HEIGHT) / 2.0).max(0.0)
}

/// 입력(무대 자리, 채팅, 멤버 수)에서 나온 세션 화면의 최종 배치.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SessionFrame {
    /// 스테이지 변환.
    pub stage: Stage,
    /// CSS 변수 값.
    pub vars: SessionLayout,
    /// 멤버 영역의 창 사각형(채팅이 켜지면 1열 폭).
    pub members: Rect,
    /// 채팅 패널의 창 사각형(꺼짐이면 None).
    pub chat: Option<Rect>,
    /// 멤버 줄 수(`--rows`).
    pub rows: u32,
    /// 멤버 목록 위쪽 padding(화면 px).
    pub members_pad_top: f32,
}

impl SessionFrame {
    /// 세션 화면 배치를 한 번에 계산한다.
    pub fn new(stage: Stage, chat: bool, member_count: u32) -> Self {
        let vars = SessionLayout::compute(&stage);
        let rows = member_rows(member_count, chat);
        Self {
            stage,
            vars,
            members: if chat { vars.members_rect_single(&stage) } else { vars.members_rect(&stage) },
            chat: chat.then(|| vars.chat_rect(&stage)),
            rows,
            members_pad_top: members_pad_top(vars.m_ih, rows),
        }
    }
}

// ---------------------------------------------------------------------------
// 세션 구름(HTML/CSS 레이어)
// ---------------------------------------------------------------------------

/// 세션 구름을 이루는 원 (cx, cy, r) 네 개. main.js L766.
pub const SESSION_CLOUD_SHAPES: [(f32, f32, f32); 4] =
    [(292.0, 190.0, 169.0), (610.0, 160.0, 250.0), (860.0, 400.0, 185.0), (150.0, 405.0, 180.0)];
/// 세션 구름의 사각형 (x, y, w, h). y에는 SESSION_CLOUD_DY를 더해 그린다. main.js L767.
pub const SESSION_CLOUD_RECT: (f32, f32, f32, f32) = (150.0, 300.0, 710.0, 285.0);
/// 세션 구름 채움 그라데이션의 세로 범위 (y0, y1). main.js L767 `y2="585"`.
pub const SESSION_CLOUD_GRADIENT_Y: (f32, f32) = (0.0, 585.0);
/// 세션 구름 그라데이션 정지점(offset). 색은 위부터 cloud-top, cloud-mid, cloud-low, cloud-foot. main.js L767.
pub const SESSION_CLOUD_GRADIENT_STOPS: [f32; 4] = [0.0, 0.42, 0.8, 1.0];

// ---------------------------------------------------------------------------
// 배경 구름 캔버스 (paintSky / drawCloud)
// ---------------------------------------------------------------------------

/// 구름 한 개의 그리기 인자.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudPaint {
    /// 캔버스 x.
    pub x: f32,
    /// 캔버스 y.
    pub y: f32,
    /// 구름 배율.
    pub scale: f32,
    /// 그림자 알파(배율 전, 테마의 cloud-shadow-rgb에 곱한다).
    pub shadow_alpha: f32,
    /// 그림자 sigma 인자(shadowBlur = sigma * 3).
    pub sigma: f32,
}

/// 첫 구름의 x. main.js L295, L312.
pub const FIRST_CLOUD_X: f32 = -66.0667;
/// 첫 구름의 그림자 알파. main.js L295.
pub const FIRST_CLOUD_ALPHA: f32 = 0.06;
/// 첫 구름의 sigma. main.js L295.
pub const FIRST_CLOUD_SIGMA: f32 = 3.742;
/// 세션/프롬프트 배경에서 첫 구름의 y. main.js L298.
pub const SESSION_FIRST_CLOUD_Y: f32 = 130.9;
/// 홈 구름 그림의 y(스테이지 좌표). main.js L300.
pub const HOME_CLOUD_Y: f32 = 100.9;
/// 큰 구름. main.js L296 `drawCloud(ctx, 306.33, 295.56, 1.3906, 0.09, 6)`.
pub const MAIN_CLOUD: CloudPaint = CloudPaint { x: 306.33, y: 295.56, scale: 1.3906, shadow_alpha: 0.09, sigma: 6.0 };
/// 그림자 blur = sigma * 이 값. main.js L268.
pub const SHADOW_BLUR_PER_SIGMA: f32 = 3.0;
/// 그림자 y 오프셋. 캔버스 변환(scale)의 영향을 받지 않는다. main.js L269.
pub const SHADOW_OFFSET_Y: f32 = 6.0;
/// 구름 그림 캔버스 왼쪽(스테이지 x). main.js L307, css L61 `left:-80px`.
pub const CLOUD_ART_LEFT: f32 = -80.0;
/// 구름 그림 캔버스 위쪽(스테이지 y). main.js L308, css L56/L61 `.create-cloud top 318 + .cloud-art top -248`.
pub const CLOUD_ART_TOP: f32 = 70.0;

/// 첫 구름(왼쪽 작은 구름)을 y에 그리는 인자.
pub const fn first_cloud(y: f32) -> CloudPaint {
    CloudPaint { x: FIRST_CLOUD_X, y, scale: 1.0, shadow_alpha: FIRST_CLOUD_ALPHA, sigma: FIRST_CLOUD_SIGMA }
}

/// `backgroundCanvas`(세션/프롬프트 등 홈이 아닌 화면): paintSky(canvas, 130.9). main.js L298.
pub const BACKGROUND_CANVAS_CLOUDS: [CloudPaint; 2] = [first_cloud(SESSION_FIRST_CLOUD_Y), MAIN_CLOUD];
/// `homeBackgroundCanvas`(홈): paintSky(canvas, null)이므로 큰 구름만. main.js L305.
pub const HOME_BACKGROUND_CANVAS_CLOUDS: [CloudPaint; 1] = [MAIN_CLOUD];
/// `cloudArtCanvas`(홈의 "구름 띄우기" 구름): 첫 구름을 (-66.0667+80, 100.9-70)에 그린다. main.js L312.
pub const CLOUD_ART_CLOUDS: [CloudPaint; 1] =
    [first_cloud(HOME_CLOUD_Y - CLOUD_ART_TOP)];
/// 구름 그림 캔버스 안에서 첫 구름의 x. main.js L312 `-66.0667 - CLOUD_ART_LEFT`.
pub const CLOUD_ART_CLOUD_X: f32 = FIRST_CLOUD_X - CLOUD_ART_LEFT;

// ---------------------------------------------------------------------------
// 설정 오버레이
// ---------------------------------------------------------------------------

/// 설정 내용 아래 여백. main.js L127.
pub const SETTINGS_BOTTOM_PAD: f32 = 25.0;
/// 제목(h2)의 top. main.js L1627 등 `top:25px`.
pub const HEADING_TOP: f32 = 25.0;
/// 왼쪽 탭 버튼의 top 목록(소리, 디스플레이, 알림, 시스템, 계정). main.js L1580.
pub const SETTINGS_TAB_TOPS: [f32; 5] = [309.5, 355.5, 401.5, 447.5, 493.5];
/// 설정 구름 사각형 (left, top, w, h). css L155. viewBox는 496x330, preserveAspectRatio none, 좌우 반전.
pub const SETTINGS_CLOUD_RECT: Rect = Rect { x: 15.0, y: -35.0, w: 1091.0, h: 733.0 };
/// 설정 구름 viewBox. main.js L1582.
pub const SETTINGS_CLOUD_VIEWBOX: (f32, f32) = (496.0, 330.0);
/// 탭 목록 (left, w, button h). css L157-158.
pub const SETTINGS_TABS_BOX: (f32, f32, f32) = (103.0, 172.0, 37.0);
/// 탭 글자 크기. css L158.
pub const SETTINGS_TAB_FONT: f32 = 20.0;
/// 내용 영역 사각형. css L161.
pub const SETTINGS_CONTENT_RECT: Rect = Rect { x: 296.0, y: 137.0, w: 566.0, h: 504.0 };
/// 내용 안쪽 폭. css L170.
pub const SETTINGS_INNER_WIDTH: f32 = 550.0;
/// 제목 left / 글자 / 줄 높이. css L171.
pub const HEADING_LEFT: f32 = 9.0;
/// 제목 글자 크기. css L171.
pub const HEADING_FONT: f32 = 26.0;
/// 제목 줄 높이. css L171.
pub const HEADING_LINE: f32 = 32.0;
/// 소제목 left / 글자 / 줄 높이. css L188.
pub const SUBHEADING_LEFT: f32 = 12.0;
/// 소제목 글자 크기. css L188.
pub const SUBHEADING_FONT: f32 = 21.0;
/// 소제목 줄 높이. css L188.
pub const SUBHEADING_LINE: f32 = 28.0;
/// 버전 버튼 (left, top, w). css L227.
pub const VERSION_BOX: (f32, f32, f32) = (103.0, 624.0, 172.0);

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 2e-3;

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() <= EPS, "{a} != {b}");
    }

    fn near_rect(r: Rect, x: f32, y: f32, w: f32, h: f32) {
        near(r.x, x);
        near(r.y, y);
        near(r.w, w);
        near(r.h, h);
    }

    /// 창을 덮는 배율로 가운데에 놓은 무대. 세션 배치의 손계산은 모두 이 기준이다.
    fn cover(w: f32, h: f32) -> Stage {
        Stage::centered(w, h, (w.max(1.0) / W).max(h.max(1.0) / H), (W / 2.0, H / 2.0))
    }

    /// 구름 상자가 창 안에 다 들어오는지.
    fn whole(s: &Stage, cloud: Rect) -> bool {
        let v = s.visible_design_rect();
        cloud.x >= v.x && cloud.y >= v.y && cloud.right() <= v.right() && cloud.bottom() <= v.bottom()
    }

    const CLOUDS: [Rect; 3] = [HOME_CLOUD_RECT, SESSION_CLOUD_BOUNDS, SETTINGS_CLOUD_RECT];

    #[test]
    fn small_windows_are_covered() {
        // 기본 크기와 최소 크기, 그리고 떨어지기 직전까지는 창을 덮는다.
        for (w, h) in [(951.0, 692.0), (714.0, 519.0), (1599.0, 1163.0)] {
            for cloud in CLOUDS {
                assert_eq!(Stage::fit(w, h, cloud), cover(w, h));
            }
        }
    }

    #[test]
    fn large_windows_show_whole_clouds() {
        // 창 비율은 제목 표시줄을 포함해 930:810 ~ 951:641 안이다.
        for (w, h) in [(1880.0, 1280.0), (1960.0, 1540.0), (2200.0, 1500.0), (3000.0, 2050.0)] {
            for cloud in CLOUDS {
                let s = Stage::fit(w, h, cloud);
                assert!(whole(&s, cloud), "{w}x{h} {cloud:?}");
                near(s.x(cloud.x + cloud.w / 2.0), w / 2.0);
                near(s.y(cloud.y + cloud.h / 2.0), h / 2.0);
            }
        }
    }

    #[test]
    fn scale_never_jumps_or_shrinks_while_growing() {
        let at = |i: u32| Stage::fit(700.0 + i as f32, (700.0 + i as f32) * 0.72, SETTINGS_CLOUD_RECT);
        for i in 0..1500 {
            let (a, b) = (at(i), at(i + 1));
            assert!(b.k >= a.k && b.k - a.k < 0.002, "k {} -> {}", a.k, b.k);
            assert!((b.ox - a.ox).abs() < 2.0 && (b.oy - a.oy).abs() < 2.0, "{a:?} -> {b:?}");
        }
    }

    #[test]
    fn moving_down_keeps_the_visible_range() {
        let s = Stage::fit(1100.0, 780.0, HOME_CLOUD_RECT);
        let (a, b) = (s.visible_design_rect(), s.moved_down(36.0).visible_design_rect());
        near_rect(b, a.x, a.y, a.w, a.h);
        near(s.moved_down(36.0).y(0.0), s.y(0.0) + 36.0);
    }

    #[test]
    fn chat_scale_stays_in_range() {
        assert_eq!(chat_percent(0), 100.0);
        assert_eq!(chat_percent(50), 80.0);
        assert_eq!(chat_percent(130), 130.0);
        assert_eq!(chat_percent(999), 150.0);
        assert_eq!(chat_zoom(0), 1.0);
        assert_eq!(chat_zoom(50), 0.8);
        assert_eq!(chat_zoom(130), 1.3);
        assert_eq!(chat_zoom(999), 1.5);
    }

    #[test]
    fn stage_cover_fit_and_mapping() {
        // 951x692: k = max(951/951, 692/692) = 1, 원점 (0,0).
        let s = cover(951.0, 692.0);
        near(s.k, 1.0);
        near(s.ox, 0.0);
        near(s.oy, 0.0);
        // 1400x900: k = max(1400/951, 900/692) = max(1.47213, 1.30058) = 1.47213
        // ox = 1400/2 - 951/2*k = 700 - 700 = 0, oy = 450 - 346*1.47213 = 450 - 509.37 = -59.37
        let s = cover(1400.0, 900.0);
        near(s.k, 1400.0 / 951.0);
        near(s.ox, 0.0);
        near(s.oy, 450.0 - 346.0 * 1400.0 / 951.0);
        // 설계 중심(475.5, 346)은 항상 창 중심.
        near(s.x(475.5), 700.0);
        near(s.y(346.0), 450.0);
        // 보이는 범위: visW = 1400/k = 951, visH = 900/k = 611.357 -> y = 346 - 305.679 = 40.321
        let v = s.visible_design_rect();
        near_rect(v, 0.0, 346.0 - 450.0 * 951.0 / 1400.0, 951.0, 900.0 * 951.0 / 1400.0);
        near(v.y, 40.3214);
        // 잘린 창(좁고 높음) 600x1000: k = max(0.63091, 1.44509) = 1.44509 (1000/692)
        // visW = 600/k = 415.2, x = 475.5 - 207.6 = 267.9
        let s = cover(600.0, 1000.0);
        near(s.k, 1000.0 / 692.0);
        near(s.visible_design_rect().x, 267.9);
        near(s.visible_design_rect().w, 415.2);
        // 0 크기 입력은 1px로 취급해 NaN이 나오지 않는다.
        assert!(cover(0.0, 0.0).k.is_finite());
    }

    #[test]
    fn member_rows_cases() {
        assert_eq!(member_rows(0, true), 1); // max(1, ...)
        assert_eq!(member_rows(5, true), 5);
        assert_eq!(member_rows(20, true), 8); // 상한 8
        assert_eq!(member_rows(5, false), 3); // ceil(5/2)
        assert_eq!(member_rows(16, false), 8);
        assert_eq!(member_rows(40, false), 8);
        // m_ih = 347.25 일 때 8줄: (347.25 - 392)/2 = -22.4 -> 0으로 잘림.
        near(members_pad_top(347.25, 8), 0.0);
        // m_ih = 463, 1줄: (463 - 49)/2 = 207
        near(members_pad_top(463.0, 1), 207.0);
    }

    #[test]
    fn layout_951x692() {
        // k = 1, vis = 0..951 x 0..692.
        // top = max(74+33 = 107, 0+20) = 107
        // bottom = max(107+140 = 247, min(537+33 = 570, 692-74 = 618)) = 570
        // left = max(190, 0+20) = 190
        // right = max(190+469 = 659, min(825, 951-20 = 931)) = 825
        let l = SessionLayout::compute(&cover(951.0, 692.0));
        near(l.k, 1.0);
        near(l.m_top, 107.0);
        near(l.m_ih, (570.0 - 107.0) * 1.0); // 463
        near(l.m_left_single, 190.0 - 16.0); // 174
        near(l.m_left, (190.0 + 762.0) / 2.0 - 286.0); // 476 - 286 = 190
        near(l.c_top, 114.0);
        near(l.c_ih, 456.0);
        near(l.c_left, 190.0 + 219.0); // 409
        near(l.c_iw, 416.0); // max(250, (825-190)*1 - 219 = 416)
        // 이 값들은 CSS 변수 미설정 시 기본값(css L333-338)과 k=1에서 일치한다:
        // m-left 476-286 = 190, c-left 190+219 = 409, c-iw 635-219 = 416, m-ih 463, c-ih 456.
        let off = SessionFrame::new(cover(951.0, 692.0), false, 6);
        near_rect(off.members, 190.0, 107.0, 572.0, 463.0);
        assert!(off.chat.is_none());
        assert_eq!(off.rows, 3);
        near(off.members_pad_top, (463.0 - 3.0 * 49.0) / 2.0); // 158
        let on = SessionFrame::new(cover(951.0, 692.0), true, 6);
        near_rect(on.members, 174.0, 107.0, 227.0, 463.0);
        let chat = on.chat.unwrap_or(Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 });
        near_rect(chat, 409.0, 114.0, 416.0, 456.0);
        near(on.members.right() + 8.0, chat.x); // 174+227 = 401, 401+8 = 409
        near(chat.right(), 825.0);
    }

    #[test]
    fn layout_713x519() {
        // k = max(713/951 = 0.74974, 519/692 = 0.75) = 0.75; ox = 356.5 - 475.5*0.75 = 0; oy = 259.5 - 346*0.75 = 0
        // visW = 713/0.75 = 950.667 -> visLeft = 475.5-475.333 = 0.1667, visRight = 950.833; visTop = 0, visBottom = 692
        // top = max(107, 20) = 107
        // bottom = max(107 + 140/0.75 = 293.67, min(570, 692 - 74/0.75 = 593.33)) = 570
        // left = max(190, 20.1667) = 190
        // right = max(190 + 469/0.75 = 815.33, min(825, 930.83)) = 825
        let l = SessionLayout::compute(&cover(713.0, 519.0));
        near(l.k, 0.75);
        near(l.m_top, 107.0);
        near(l.m_ih, 463.0 * 0.75); // 347.25
        near(l.m_left_single, 190.0 - 16.0 / 0.75); // 190 - 21.3333 = 168.6667
        near(l.m_left, 476.0 - 286.0 / 0.75); // 476 - 381.3333 = 94.6667
        near(l.c_top, 114.0);
        near(l.c_ih, 456.0 * 0.75); // 342
        near(l.c_left, 190.0 + 219.0 / 0.75); // 190 + 292 = 482
        near(l.c_iw, 635.0 * 0.75 - 219.0); // 476.25 - 219 = 257.25
        // 창 좌표: x_win = 356.5 + (x - 475.5)*0.75, y_win = 259.5 + (y - 346)*0.75
        // 멤버(2열) x = 356.5 + (94.6667-475.5)*0.75 = 356.5 - 285.625 = 70.875; y = 259.5 + (107-346)*0.75 = 80.25
        let off = SessionFrame::new(cover(713.0, 519.0), false, 10);
        near_rect(off.members, 70.875, 80.25, 572.0, 347.25);
        assert_eq!(off.rows, 5);
        near(off.members_pad_top, (347.25 - 5.0 * 49.0) / 2.0); // 51.125
        // 채팅 켬: 멤버 x = 356.5 + (168.6667-475.5)*0.75 = 126.375, 폭 227
        // 채팅 x = 356.5 + (482-475.5)*0.75 = 361.375, y = 259.5 + (114-346)*0.75 = 85.5
        let on = SessionFrame::new(cover(713.0, 519.0), true, 10);
        near_rect(on.members, 126.375, 80.25, 227.0, 347.25);
        let chat = on.chat.unwrap_or(Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 });
        near_rect(chat, 361.375, 85.5, 257.25, 342.0);
        // 오른쪽 끝 = 361.375 + 257.25 = 618.625 = 356.5 + (825-475.5)*0.75
        near(chat.right(), 356.5 + (825.0 - 475.5) * 0.75);
        // 멤버 10명, 채팅 켬이면 줄 수 8로 상한: (347.25 - 392)/2 < 0 -> 0
        near(on.members_pad_top, 0.0);
        assert_eq!(on.rows, 8);
    }

    #[test]
    fn layout_1400x900() {
        // k = 1400/951 = 1.472135; visW = 951, visH = 900*951/1400 = 611.357
        // visTop = 346 - 305.679 = 40.321, visBottom = 651.679
        // top = max(107, 60.321) = 107
        // bottom = max(107 + 140/k = 202.1, min(570, 651.679 - 74/k = 601.41)) = 570
        // left = max(190, 20) = 190; right = max(190 + 469/k = 508.6, min(825, 931)) = 825
        let l = SessionLayout::compute(&cover(1400.0, 900.0));
        near(l.k, 1.472135);
        near(l.m_top, 107.0);
        near(l.m_ih, 463.0 * 1.472135); // 681.598
        near(l.m_left_single, 190.0 - 16.0 / 1.472135); // 190 - 10.8686 = 179.1314
        near(l.m_left, 476.0 - 286.0 / 1.472135); // 476 - 194.2757 = 281.7243
        near(l.c_ih, 456.0 * 1.472135); // 671.293
        near(l.c_left, 190.0 + 219.0 / 1.472135); // 190 + 148.7636 = 338.7636
        near(l.c_iw, 635.0 * 1.472135 - 219.0); // 934.805 - 219 = 715.805
        // ox = 0, oy = 450 - 346*1.472135 = -59.3402 ; 창 y = oy + 107*k = -59.3402 + 157.5 = 98.160
        // 멤버(2열) x = 0 + 281.7243*1.472135 = 414.736 (= 700 + 0.5k - 286)
        let off = SessionFrame::new(cover(1400.0, 900.0), false, 3);
        near_rect(off.members, 414.736, 98.160, 572.0, 681.598);
        // 채팅 켬: 멤버 x = 179.1314*k = 263.706; 채팅 x = 338.7636*k = 498.706, y = -59.3402 + 114k = 108.465
        let on = SessionFrame::new(cover(1400.0, 900.0), true, 3);
        near_rect(on.members, 263.706, 98.160, 227.0, 681.598);
        let chat = on.chat.unwrap_or(Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 });
        near_rect(chat, 498.706, 108.465, 715.805, 671.293);
        // 채팅 오른쪽 끝 = 1214.511 = 825*k - 0 ... (825*1.472135 = 1214.51)
        near(chat.right(), 825.0 * 1.472135);
    }

    #[test]
    fn layout_wide_2000x700() {
        // k = max(2000/951 = 2.10305, 700/692 = 1.01156) = 2.103049; visH = 700/k = 332.85
        // visTop = 346 - 166.425 = 179.575, visBottom = 512.425
        // top = max(107, 199.575) = 199.575
        // bottom = max(199.575 + 140/k = 266.15, min(570, 512.425 - 74/k = 477.238)) = 477.238
        // left = 190; right = max(190 + 469/k = 413.0, min(825, 931)) = 825
        let l = SessionLayout::compute(&cover(2000.0, 700.0));
        near(l.k, 2.103049);
        near(l.m_top, 199.575);
        near(l.m_ih, (477.238 - 199.575) * 2.103049); // 277.663*2.103049 = 583.939
        near(l.m_left, 476.0 - 286.0 / 2.103049); // 476 - 135.993 = 340.007
        near(l.c_top, 206.575);
        near(l.c_ih, (477.238 - 206.575) * 2.103049); // 569.218
        near(l.c_left, 190.0 + 219.0 / 2.103049); // 294.1345
        near(l.c_iw, 635.0 * 2.103049 - 219.0); // 1335.436 - 219 = 1116.436
        // oy = 350 - 346*k = -377.6 ; 창 y = 199.575*k - 377.6 = 42.061
        let off = SessionFrame::new(cover(2000.0, 700.0), false, 4);
        near_rect(off.members, 715.052, 42.061, 572.0, 583.939);
        let on = SessionFrame::new(cover(2000.0, 700.0), true, 4);
        near_rect(on.members, 383.579, 42.061, 227.0, 583.939);
        let chat = on.chat.unwrap_or(Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 });
        near_rect(chat, 618.579, 56.782, 1116.436, 569.218);
    }

    #[test]
    fn layout_tall_600x1000() {
        // k = max(600/951 = 0.63091, 1000/692 = 1.445087) = 1.445087; visW = 600/k = 415.2
        // visLeft = 475.5 - 207.6 = 267.9, visRight = 683.1; visTop = 0, visBottom = 692
        // top = max(107, 20) = 107; bottom = max(107+96.9, min(570, 692 - 51.2 = 640.8)) = 570
        // left = max(190, 287.9) = 287.9
        // right = max(287.9 + 469/k = 612.45, min(825, 683.1 - 20 = 663.1)) = 663.1
        let l = SessionLayout::compute(&cover(600.0, 1000.0));
        near(l.k, 1.445087);
        near(l.m_top, 107.0);
        near(l.m_ih, 463.0 * 1.445087); // 669.075
        near(l.m_left_single, 287.9 - 16.0 / 1.445087); // 287.9 - 11.072 = 276.828
        near(l.m_left, (287.9 + 663.1) / 2.0 - 286.0 / 1.445087); // 475.5 - 197.912 = 277.588
        near(l.c_left, 287.9 + 219.0 / 1.445087); // 287.9 + 151.548 = 439.448
        near(l.c_iw, (663.1 - 287.9) * 1.445087 - 219.0); // 542.197 - 219 = 323.197
        // ox = 300 - 475.5*k = -387.17.. ; 창 x(2열) = 277.588*1.445087 - 387.17 = 14.0
        let off = SessionFrame::new(cover(600.0, 1000.0), false, 2);
        near_rect(off.members, 14.0, 154.624, 572.0, 669.075);
        let on = SessionFrame::new(cover(600.0, 1000.0), true, 2);
        let chat = on.chat.unwrap_or(Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 });
        near_rect(chat, 247.902, 164.740, 323.197, 658.960);
        // 채팅 오른쪽 끝 = 창 폭 - 20*k = 600 - 28.9 = 571.1
        near(chat.right(), 600.0 - 20.0 * 1.445087);
    }

    #[test]
    fn layout_chat_min_width_clamp() {
        // 450x1000(최소 창 크기보다 작지만 함수 검증용): k = 1.445087, visW = 311.4
        // visLeft = 319.8, visRight = 631.2 -> left = 339.8
        // right = max(339.8 + 469/k = 664.348, min(825, 611.2)) = 664.348  (최소 폭 보장이 우선)
        // c_iw = max(250, (664.348 - 339.8)*k - 219 = 469 - 219 = 250) = 250
        let l = SessionLayout::compute(&cover(450.0, 1000.0));
        near(l.c_iw, CHAT_MIN_WIDTH);
        near(l.c_left, 339.8 + 219.0 / 1.445087);
    }

    #[test]
    fn sky_constants() {
        assert_eq!(BACKGROUND_CANVAS_CLOUDS[0].y, 130.9);
        assert_eq!(BACKGROUND_CANVAS_CLOUDS[1], MAIN_CLOUD);
        assert_eq!(HOME_BACKGROUND_CANVAS_CLOUDS.len(), 1);
        // 구름 그림 캔버스: x = -66.0667 + 80 = 13.9333, y = 100.9 - 70 = 30.9
        near(CLOUD_ART_CLOUD_X, 13.9333);
        near(CLOUD_ART_CLOUDS[0].y, 30.9);
    }
}
