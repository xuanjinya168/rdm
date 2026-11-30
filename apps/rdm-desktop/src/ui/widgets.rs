use gpui_kit::component::button::*;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;

pub fn labeled_input(label: &'static str, state: &Entity<InputState>) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(div().text_sm().child(label))
        .child(Input::new(state))
}

pub fn primary_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id).primary().label(label)
}

pub fn ghost_button(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Button {
    Button::new(id).ghost().label(label)
}

pub fn option_chip(id: impl Into<SharedString>, label: impl Into<SharedString>, active: bool) -> Button {
    let button = Button::new(id).label(label);
    if active {
        button.primary()
    } else {
        button.ghost()
    }
}
