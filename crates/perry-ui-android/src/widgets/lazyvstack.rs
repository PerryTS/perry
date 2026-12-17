//! `LazyVStack` over a `ListView` (`PerryLazyList.kt`): the render closure runs for a row
//! when it becomes visible, and what it created is released when the row leaves the screen.

use crate::{callback, jni_bridge};
use jni::objects::{JClass, JObject};
use jni::{Env, EnvUnowned, JValue};
use perry_ui::lazy_list;

/// Runs `f` on the Kotlin list behind `handle`; `None` when that is not a `LazyVStack`.
fn with_list<R>(handle: i64, f: impl FnOnce(&mut Env, &JObject) -> R) -> Option<R> {
    let view = super::get_widget(handle).filter(|_| lazy_list::is_open(handle))?;
    Some(jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let result = f(env, view.as_obj());
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
        result
    }))
}

/// A row count as the `int` a `ListView` takes.
fn clamp(count: i64) -> i32 {
    count.clamp(0, i32::MAX.into()) as i32
}

pub fn create(count: f64, render: f64) -> i64 {
    let handle = jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let bridge = jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
        let class: &JClass = &bridge;
        let view = env
            .call_static_method(
                class,
                jni::jni_str!("createLazyList"),
                jni::jni_sig!("()Landroid/view/View;"),
                &[],
            )
            .expect("Failed to create LazyVStack")
            .l()
            .unwrap();
        let handle = super::register_widget(jni_bridge::new_global_ref(env, view).unwrap());
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
        handle
    });
    let row_count = clamp(count as i64);
    lazy_list::open(handle, row_count.into(), render);
    with_list(handle, |env, view| {
        env.call_method(
            view,
            jni::jni_str!("start"),
            jni::jni_sig!("(JI)V"),
            &[JValue::Long(handle), JValue::Int(row_count)],
        )
        .expect("LazyVStack start failed");
    });
    handle
}

pub fn update(handle: i64, count: i64) {
    let count = clamp(count);
    lazy_list::set_count(handle, count.into());
    with_list(handle, |env, view| {
        env.call_method(
            view,
            jni::jni_str!("update"),
            jni::jni_sig!("(I)V"),
            &[JValue::Int(count)],
        )
        .expect("LazyVStack update failed");
    });
}

pub fn set_row_height(handle: i64, height: f64) {
    with_list(handle, |env, view| {
        env.call_method(
            view,
            jni::jni_str!("setRowHeight"),
            jni::jni_sig!("(D)V"),
            &[JValue::Double(height)],
        )
        .expect("LazyVStack setRowHeight failed");
    });
}

pub fn set_scroll_end_callback(handle: i64, callback: f64, threshold_items: i64) {
    lazy_list::on_end(handle, callback, threshold_items);
    with_list(handle, |env, view| {
        env.call_method(
            view,
            jni::jni_str!("setScrollEndCallback"),
            jni::jni_sig!("(J)V"),
            &[JValue::Long(callback::register(callback))],
        )
        .expect("LazyVStack setScrollEndCallback failed");
    });
}

/// The scroll position, which `View.getScrollY` does not report for a `ListView`.
pub fn offset(handle: i64) -> Option<f64> {
    with_list(handle, |env, view| {
        env.call_method(view, jni::jni_str!("offset"), jni::jni_sig!("()D"), &[])
            .expect("LazyVStack offset failed")
            .d()
            .unwrap()
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_perry_app_PerryBridge_nativeLazyRow(
    mut raw: EnvUnowned,
    _: JClass,
    list: i64,
    position: i32,
    row: i64,
) -> jni::sys::jobject {
    let Some(rendered) = lazy_list::render(list, position.into()) else {
        return std::ptr::null_mut();
    };
    let view = super::get_widget(rendered.widget);
    lazy_list::keep(list, row, rendered);
    let Some(view) = view else {
        return std::ptr::null_mut();
    };
    jni_bridge::with_unowned_env(&mut raw, |env| {
        env.new_local_ref(view.as_obj()).unwrap().into_raw()
    })
}

/// A row left the screen or was reloaded: release what its render created.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_perry_app_PerryBridge_nativeLazyRowGone(
    _: EnvUnowned,
    _: JClass,
    list: i64,
    row: i64,
) {
    lazy_list::forget(list, row);
}

/// Whether the list should ask for more rows, with `below` the height of the rows under the
/// visible ones.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_perry_app_PerryBridge_nativeLazyScrolled(
    _: EnvUnowned,
    _: JClass,
    list: i64,
    below: f64,
    row_height: f64,
) -> bool {
    // The list calls the callback itself, after the layout that reports the scroll.
    lazy_list::scrolled(list, below, row_height).is_some()
}
