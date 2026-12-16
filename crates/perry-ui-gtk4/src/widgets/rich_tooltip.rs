//! A rich tooltip is a `GtkPopover`: `GtkTooltip` only takes text or an image.

use gtk4::glib;
use gtk4::prelude::*;
use perry_ui::tooltip;
use std::cell::RefCell;
use std::rc::Rc;

enum State {
    Hidden,
    Waiting(glib::SourceId),
    Shown(gtk4::Popover),
}

/// End the wait, or take the popover away.
fn hide(state: &RefCell<State>) {
    match state.replace(State::Hidden) {
        State::Hidden => {}
        State::Waiting(timer) => timer.remove(),
        State::Shown(popover) => {
            popover.popdown();
            // Another popover can take the content later.
            popover.set_child(gtk4::Widget::NONE);
            popover.unparent();
        }
    }
}

fn show(handle: i64, owner: &gtk4::Widget) -> State {
    let Some(content) = tooltip::get(handle).and_then(|tip| super::get_widget(tip.content)) else {
        return State::Hidden;
    };
    if let Some(parent) = content.parent().and_downcast::<gtk4::Box>() {
        parent.remove(&content);
    }
    let popover = gtk4::Popover::new();
    popover.set_parent(owner);
    popover.set_autohide(false);
    popover.set_has_arrow(true);
    popover.set_position(gtk4::PositionType::Bottom);
    popover.set_child(Some(&content));
    popover.popup();
    State::Shown(popover)
}

pub fn watch(handle: i64, first: bool) {
    let Some(widget) = super::get_widget(handle).filter(|_| first) else {
        return;
    };
    let state = Rc::new(RefCell::new(State::Hidden));
    let motion = gtk4::EventControllerMotion::new();
    motion.connect_enter({
        let state = state.clone();
        move |motion, _, _| {
            hide(&state);
            let (Some(tip), Some(owner)) = (tooltip::get(handle), motion.widget()) else {
                return;
            };
            let waiting = state.clone();
            let timer = glib::timeout_add_local_once(tip.delay, move || {
                // The timer is over, so it is not removed.
                waiting.replace(State::Hidden);
                let shown = show(handle, &owner);
                waiting.replace(shown);
            });
            state.replace(State::Waiting(timer));
        }
    });
    motion.connect_leave(move |_| hide(&state));
    widget.add_controller(motion);
}
