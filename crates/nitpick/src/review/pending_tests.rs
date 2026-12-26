use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AppContext as _, Context, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div,
};
use gpui_component::Root;

struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

fn press(cx: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    draw(cx);
}

fn discards_after(cx: &mut TestAppContext, keys: &[&'static str]) -> usize {
    cx.update(|cx| {
        gpui_component::init(cx);
        cx.set_reduce_motion(true);
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| Empty);
        Root::new(view, window, cx)
    });
    let discards = Rc::new(Cell::new(0));
    let counter = discards.clone();
    cx.update(|window, cx| {
        super::confirm_discard_comment(window, cx, move |_, _| counter.set(counter.get() + 1));
    });
    for _ in 0..3 {
        draw(cx);
    }
    for key in keys {
        press(cx, key);
    }
    discards.get()
}

#[gpui::test]
fn enter_in_a_fresh_danger_dialog_keeps_the_comment(cx: &mut TestAppContext) {
    assert_eq!(discards_after(cx, &["enter"]), 0);
}

#[gpui::test]
fn enter_on_the_danger_button_discards(cx: &mut TestAppContext) {
    assert_eq!(discards_after(cx, &["tab", "enter"]), 1);
}
