//! 스파이크: GPUI 창을 PNG로 저장한다. Window::render_to_image(test-support)로 오프스크린 렌더한다.
use gpui::*;
use std::{path::PathBuf, time::Duration};

struct Demo;

impl Render for Demo {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0xeaf3ff))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_4()
            // 알아보기 쉬운 색 둥근 사각형
            .child(div().w(px(200.0)).h(px(80.0)).rounded(px(24.0)).bg(rgb(0xff7a45)))
            .child(div().font_family("Apple SD Gothic Neo").text_size(px(24.0)).text_color(rgb(0x1a2b4c)).child("구름방 스크린샷 시험"))
    }
}

fn main() {
    let out: PathBuf = std::env::args().nth(1).expect("usage: spike_screenshot <out.png>").into();
    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(400.0), px(240.0)), cx))),
            ..Default::default()
        };
        let (handle, _) = cloudroom_app::open_window(options, cx, |_, cx| cx.new(|_| Demo)).expect("window");
        // 첫 프레임이 그려질 시간을 준 뒤 한 번 찍고 끝낸다.
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(800)).await;
            let result = cx.update(|cx| cx.update_window(handle, |_, window, _| window.render_to_image())).and_then(|r| r);
            match result {
                Ok(img) => {
                    let size = img.size();
                    let mut rgba = Vec::with_capacity(img.as_bytes().len());
                    for p in img.pixels() { rgba.extend_from_slice(&[p[2], p[1], p[0], p[3]]); } // BGRA -> RGBA
                    let raw = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, rgba).expect("pixel buffer");
                    let mut file = std::fs::File::create(&out).expect("save");
                    image::DynamicImage::ImageRgba8(raw).write_to(&mut file, image::ImageFormat::Png).expect("save");
                    println!("saved {} {}x{}", out.display(), size.width.0, size.height.0);
                }
                Err(e) => eprintln!("capture failed: {e:#}"),
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
