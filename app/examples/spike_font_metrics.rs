//! 스파이크: GPUI 글꼴 지표 측정. 창 없이 텍스트 시스템만 만들어 TSV로 찍고 바로 끝낸다.
use gpui::*;
use std::sync::Arc;

const FAMILY: &str = "Apple SD Gothic Neo";
const SIZES: [f32; 5] = [14.0, 18.0, 26.0, 40.0, 44.0];
const WEIGHTS: [f32; 3] = [400.0, 700.0, 800.0];
const STRINGS: [&str; 7] = [
    "좋은 아침이에요",
    "게스트 님!",
    "구름 띄우기",
    "구름 찾기",
    "코드 입력",
    "ABCDEF",
    "오늘 회의는 3시 30분에 시작해요 (Room A-12). Please join with code XK94QZ, 늦으면 알려주세요!",
];

fn font(weight: f32) -> Font {
    Font { family: FAMILY.into(), features: FontFeatures::default(), fallbacks: None, weight: FontWeight(weight), style: FontStyle::Normal }
}

fn run(len: usize, weight: f32) -> TextRun {
    TextRun { len, font: font(weight), color: black(), background_color: None, underline: None, strikethrough: None }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let ts: Arc<TextSystem> = cx.text_system().clone();
        let wts = WindowTextSystem::new(ts.clone());
        println!("# 설치된 글꼴 중 이름에 Gothic 포함: {:?}", ts.all_font_names().iter().filter(|n| n.contains("Gothic")).collect::<Vec<_>>());
        // 가중치별로 어떤 면이 선택되는지: FontId가 같으면 같은 면이다.
        println!("kind\tweight\tfont_id\tascent_at_100\tdescent_at_100");
        for w in [100.0, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0, 900.0] {
            let id = ts.resolve_font(&font(w));
            println!("face\t{w}\t{}\t{:.4}\t{:.4}", id.0, f32::from(ts.ascent(id, px(100.0))), f32::from(ts.descent(id, px(100.0))));
        }
        // 없는 글꼴 이름은 폴백으로 간다.
        let missing = Font { family: "Nope Sans".into(), ..font(400.0) };
        println!("face\tmissing_family\t{}", ts.resolve_font(&missing).0);
        println!("kind\tstring_idx\tsize\tweight\tfont_id\twidth\tascent\tdescent\tcharsum\ttext");
        for (si, s) in STRINGS.iter().enumerate() {
            for size in SIZES {
                for w in WEIGHTS {
                    let l = wts.layout_line(*s, px(size), &[run(s.len(), w)], None);
                    let fid = l.runs.first().map(|r| r.font_id.0).unwrap_or(usize::MAX);
                    // 줄바꿈기는 글자별 폭의 합을 쓰므로 함께 잰다.
                    let id = ts.resolve_font(&font(w));
                    let charsum: f32 = s.chars().map(|c| f32::from(ts.layout_width(id, px(size), c))).sum();
                    println!("line\t{si}\t{size}\t{w}\t{fid}\t{:.4}\t{:.4}\t{:.4}\t{charsum:.4}\t{s}", f32::from(l.width), f32::from(l.ascent), f32::from(l.descent));
                }
            }
        }
        cx.quit();
    });
}
