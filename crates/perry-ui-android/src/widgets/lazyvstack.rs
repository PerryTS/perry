//! `LazyVStack` over a `ListView` (`PerryLazyList.kt`): the render closure runs for a row
//! when it becomes visible, and what it created is released when the row leaves the screen.

use crate::{callback, jni_bridge};
use jni::objects::{JClass, JObject};
use jni::{Env, EnvUnowned, JValue};
use perry_ui::reactive::owner::{self, OwnerId};
use perry_ui::scroll_end::ScrollEnd;
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
}

struct Entry {
    row_count: i32,
    render_closure: f64,
    scroll_end: Option<ScrollEnd>,
    /// Owner the rows are created under: the one current at `create`.
    parent_owner: Option<OwnerId>,
    /// The owner of everything each live row's render created.
    rows: HashMap<i64, OwnerId>,
}

thread_local! {
    /// By widget handle. The UI thread runs the program and the list's callbacks.
    static LISTS: RefCell<HashMap<i64, Entry>> = RefCell::new(HashMap::new());
}

pub(crate) fn scan_android_lazyvstack_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    LISTS.with_borrow_mut(|lists| {
        for entry in lists.values_mut() {
            visitor.visit_nanbox_f64_slot(&mut entry.render_closure);
        }
    });
}

/// Runs `f` on the Kotlin list behind `handle`; `None` when that is not a `LazyVStack`.
fn with_list<R>(handle: i64, f: impl FnOnce(&mut Env, &JObject) -> R) -> Option<R> {
    let view = super::get_widget(handle)
        .filter(|_| LISTS.with_borrow(|lists| lists.contains_key(&handle)))?;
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

pub fn create(count: f64, render_closure: f64) -> i64 {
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
    LISTS.with_borrow_mut(|lists| {
        lists.insert(
            handle,
            Entry {
                row_count,
                render_closure,
                scroll_end: None,
                parent_owner: owner::current(),
                rows: HashMap::new(),
            },
        )
    });
    owner::on_cleanup(move || {
        LISTS.with_borrow_mut(|lists| lists.remove(&handle));
    });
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
    LISTS.with_borrow_mut(|lists| {
        let Some(entry) = lists.get_mut(&handle) else {
            return;
        };
        if let Some(scroll_end) = entry
            .scroll_end
            .as_mut()
            .filter(|_| count > entry.row_count)
        {
            scroll_end.grew();
        }
        entry.row_count = count;
    });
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

/// Fire `callback` once within `threshold_items` rows of the end (0 or less: 5). It can fire
/// again after the user scrolls back or the list grows.
pub fn set_scroll_end_callback(handle: i64, callback: f64, threshold_items: i64) {
    LISTS.with_borrow_mut(|lists| {
        if let Some(entry) = lists.get_mut(&handle) {
            entry.scroll_end = Some(ScrollEnd::new(threshold_items));
        }
    });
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
    crate::catch_panic(
        "LazyVStack row",
        AssertUnwindSafe(|| {
            let Some((render_closure, parent)) = LISTS.with_borrow(|lists| {
                let entry = lists.get(&list)?;
                Some((entry.render_closure, entry.parent_owner))
            }) else {
                return 0;
            };
            let row_owner = owner::create(parent);
            LISTS.with_borrow_mut(|lists| {
                lists
                    .get_mut(&list)
                    .map(|entry| entry.rows.insert(row, row_owner))
            });
            let child = owner::with_owner(row_owner, || unsafe {
                js_closure_call1(
                    js_nanbox_get_pointer(render_closure) as *const u8,
                    perry_ffi::JsThis::UNDEFINED,
                    position as f64,
                )
            });
            let Some(view) = super::get_widget(child.to_bits() as i64) else {
                return 0;
            };
            jni_bridge::with_unowned_env(&mut raw, |env| {
                env.new_local_ref(view.as_obj()).unwrap().into_raw() as i64
            })
        }),
    ) as jni::sys::jobject
}

/// A row left the screen or was reloaded: release what its render created.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_perry_app_PerryBridge_nativeLazyRowGone(
    _: EnvUnowned,
    _: JClass,
    list: i64,
    row: i64,
) {
    crate::catch_panic_void("LazyVStack row release", || {
        let row_owner = LISTS.with_borrow_mut(|lists| lists.get_mut(&list)?.rows.remove(&row));
        if let Some(row_owner) = row_owner {
            owner::dispose(row_owner);
        }
    });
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
    LISTS.with_borrow_mut(|lists| {
        let scroll_end = lists.get_mut(&list).and_then(|e| e.scroll_end.as_mut());
        scroll_end.is_some_and(|end| end.scrolled(below, row_height))
    })
}
