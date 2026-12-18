//! 끄는 동안 포인터를 창 전체에서 따라가는 길. 슬라이더, 스크롤바, 밸런스 슬라이더가 함께 쓴다.
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;

/// 부품의 창 좌표 자리를 재고, 끄는 동안에는 포인터를 따라가는 보이지 않는 층.
pub fn drag_layer<T: 'static>(
    entity: Entity<T>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    dragging: bool,
    moved: impl Fn(&mut T, Point<Pixels>, &Window, &mut Context<T>) + 'static,
    released: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> Canvas<()> {
    canvas(
        move |b, _, _| bounds.set(b),
        move |_, _, window, _| {
            if dragging {
                follow_pointer(window, &entity, moved, released);
            }
        },
    )
    .absolute()
    .size_full()
}

/// 이번 프레임 동안 창 전체의 포인터 이동과 왼쪽 버튼 놓기를 엔티티에 넘긴다. 포인터가 부품을 벗어나도 따라간다.
/// 끄는 동안 그릴 때(paint)마다 부른다. 끄는 중인지는 받는 쪽이 본다.
pub fn follow_pointer<T: 'static>(
    window: &mut Window,
    entity: &Entity<T>,
    moved: impl Fn(&mut T, Point<Pixels>, &Window, &mut Context<T>) + 'static,
    released: impl Fn(&mut T, &mut Context<T>) + 'static,
) {
    let e = entity.clone();
    window.on_mouse_event(move |ev: &MouseMoveEvent, _, window, cx| e.update(cx, |this, cx| moved(this, ev.position, window, cx)));
    let e = entity.clone();
    window.on_mouse_event(move |ev: &MouseUpEvent, _, _, cx| {
        if ev.button == MouseButton::Left {
            e.update(cx, |this, cx| released(this, cx));
        }
    });
}
