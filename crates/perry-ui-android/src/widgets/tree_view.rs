//! Tree view. `ExpandableListView` has two levels at most, so a `ListView` draws the open nodes of
//! `perry_ui::tree` as indented rows, and a tap opens or closes a node with children.

use crate::callback;
use crate::jni_bridge;
use jni::objects::JObject;
use jni::JValue;
use perry_ui::js;
use perry_ui::tree::{self, Outline, Row};
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

struct Tree {
    outline: Outline,
    on_select: i64,
    selected: i64,
}

/// Not thread-local: the program and the taps run on different threads.
static TREES: Mutex<Option<HashMap<i64, Tree>>> = Mutex::new(None);

fn with_tree<T>(handle: i64, f: impl FnOnce(&mut Tree) -> T) -> Option<T> {
    let mut trees = TREES.lock().unwrap_or_else(PoisonError::into_inner);
    trees.as_mut()?.get_mut(&handle).map(f)
}

pub fn create(root: i64, on_select: f64) -> i64 {
    let cb_key = if on_select != 0.0 {
        callback::register(on_select)
    } else {
        0
    };
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let bridge_class =
            jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
        let bridge_cls: &jni::objects::JClass = &bridge_class;
        let result = env.call_static_method(
            bridge_cls,
            jni::jni_str!("treeViewCreate"),
            jni::jni_sig!("(J)Landroid/widget/ListView;"),
            &[JValue::Long(cb_key)],
        );
        let handle = match result {
            Ok(jv) => match jv.l() {
                Ok(obj) if !obj.is_null() => {
                    let g = jni_bridge::new_global_ref(env, obj).expect("global-ref TreeView");
                    super::register_widget(g)
                }
                _ => 0,
            },
            Err(_) => {
                if env.exception_check() {
                    let _ = env.exception_describe();
                    let _ = env.exception_clear();
                }
                0
            }
        };
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }

        if handle != 0 {
            let tree = Tree {
                outline: Outline::new(root),
                on_select: cb_key,
                selected: 0,
            };
            TREES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert_default()
                .insert(handle, tree);
            refresh(handle);
        }
        handle
    })
}

pub fn expand_all(handle: i64) {
    with_tree(handle, |tree| tree.outline.expand_all());
    refresh(handle);
}

pub fn collapse_all(handle: i64) {
    with_tree(handle, |tree| tree.outline.collapse_all());
    refresh(handle);
}

/// The id of the last node the user tapped, or `undefined` without one.
pub fn get_selected_id(handle: i64) -> f64 {
    let node = with_tree(handle, |tree| tree.selected);
    js::optional_string(node.and_then(tree::id).as_deref())
}

fn tapped(handle: i64, node: i64) {
    let branch = tree::is_branch(node);
    let on_select = with_tree(handle, |tree| {
        tree.selected = node;
        if branch {
            tree.outline.toggle(node);
        }
        tree.on_select
    });
    if branch {
        refresh(handle);
    }
    if let (Some(on_select), Some(id)) = (on_select.filter(|&key| key != 0), tree::id(node)) {
        callback::invoke1(on_select, js::string(&id));
    }
}

/// The text of each row and the node it draws.
fn rows(outline: &Outline) -> (Vec<String>, Vec<i64>) {
    let text = |&Row { node, depth }: &Row| {
        let arrow = match (tree::is_branch(node), outline.is_open(node)) {
            (false, _) => "  ",
            (true, true) => "▾ ",
            (true, false) => "▸ ",
        };
        let label = tree::label(node).unwrap_or_default();
        format!("{}{arrow}{label}", "    ".repeat(depth))
    };
    let rows = outline.rows();
    (
        rows.iter().map(text).collect(),
        rows.iter().map(|row| row.node).collect(),
    )
}

/// The lock spans reading the rows and posting them, so the last rows posted are the newest.
fn refresh(handle: i64) {
    static ORDER: Mutex<()> = Mutex::new(());
    let _order = ORDER.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    let Some((rows, nodes)) = with_tree(handle, |tree| rows(&tree.outline)) else {
        return;
    };
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 64);

        let str_class = env
            .find_class(jni::jni_str!("java/lang/String"))
            .expect("String class");
        let rows_arr = env
            .new_object_array(rows.len() as i32, &str_class, &JObject::null())
            .expect("rows array");
        for (i, row) in rows.iter().enumerate() {
            let js = env.new_string(row).expect("row string");
            let _ = rows_arr.set_element(env, i, &js);
        }
        let nodes_arr = env.new_long_array(nodes.len()).expect("nodes array");
        let _ = nodes_arr.set_region(env, 0, &nodes);

        let bridge_class =
            jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
        let bridge_cls: &jni::objects::JClass = &bridge_class;
        let _ = env.call_static_method(
            bridge_cls,
            jni::jni_str!("treeViewRefresh"),
            jni::jni_sig!("(JLandroid/widget/ListView;[Ljava/lang/String;[J)V"),
            &[
                JValue::Long(handle),
                JValue::Object(view.as_obj()),
                JValue::Object(&rows_arr),
                JValue::Object(&nodes_arr),
            ],
        );
        if env.exception_check() {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
    })
}

/// Runs on the UI thread.
#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryBridge_nativeTreeRowTapped(
    _env: jni::EnvUnowned,
    _class: jni::objects::JClass,
    handle: jni::sys::jlong,
    node: jni::sys::jlong,
) {
    tapped(handle, node);
}
