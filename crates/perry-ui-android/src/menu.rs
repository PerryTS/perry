//! Context menus. The activity reads their items when it opens one.

use std::cell::RefCell;
use std::collections::HashMap;

use jni::JValue;
use perry_ui::menu::{self, Item};

use crate::{callback, jni_bridge};

pub use perry_ui::menu::create;

thread_local! {
    /// The key of the callback of each action.
    static CALLBACK_KEYS: RefCell<HashMap<u32, i64>> = RefCell::default();
}

pub fn add_item(menu: i64, title: *const u8, callback: f64) {
    if let Some(action) = menu::append(menu, title, "") {
        let key = callback::register(callback);
        CALLBACK_KEYS.with_borrow_mut(|keys| keys.insert(action.id, key));
    }
}

/// A long press on the widget opens the menu.
pub fn set_context_menu(widget: i64, menu: i64) {
    let Some(view) = crate::widgets::get_widget(widget) else {
        return;
    };
    jni_bridge::in_frame(8, |env| {
        let bridge = jni_bridge::with_cache(|cache| env.new_local_ref(&cache.perry_bridge_class))?;
        env.call_static_method(
            &bridge,
            jni::jni_str!("setContextMenu"),
            jni::jni_sig!("(Landroid/view/View;J)V"),
            &[JValue::Object(view.as_obj()), JValue::Long(menu)],
        )
        .map(drop)
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryBridge_nativeGetMenuItemCount(
    _env: jni::EnvUnowned,
    _class: jni::objects::JClass,
    menu: jni::sys::jlong,
) -> jni::sys::jint {
    menu::items(menu).len() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryBridge_nativeGetMenuItemTitle(
    mut env: jni::EnvUnowned,
    _class: jni::objects::JClass,
    menu: jni::sys::jlong,
    index: jni::sys::jint,
) -> jni::sys::jstring {
    let title = match menu::items(menu).get(index as usize) {
        Some(Item::Action(action)) => action.title.clone(),
        _ => String::new(),
    };
    jni_bridge::with_unowned_env(&mut env, |env| {
        env.new_string(&title)
            .expect("Failed to create JNI string")
            .into_raw()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryBridge_nativeMenuItemSelected(
    _env: jni::EnvUnowned,
    _class: jni::objects::JClass,
    menu: jni::sys::jlong,
    index: jni::sys::jint,
) {
    if let Some(Item::Action(action)) = menu::items(menu).get(index as usize) {
        let key = CALLBACK_KEYS.with_borrow(|keys| keys.get(&action.id).copied());
        if let Some(key) = key {
            callback::invoke0(key);
        }
    }
}
