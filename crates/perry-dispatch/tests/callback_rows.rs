//! R-UI-ROW drift test: a `Callback` row says what the runtime calls the
//! closure with; the runtime must do that. Each check reads the runtime
//! source the row's callback reaches and compares it with the row.

use perry_dispatch::{
    ArgKind, Callback, CbArg, CbResult, MethodRow, PERRY_UI_INSTANCE_TABLE, PERRY_UI_TABLE,
    perry_ui_hand_lookup, perry_ui_lookup,
};
use std::path::{Path, PathBuf};

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn source(rel: &str) -> String {
    std::fs::read_to_string(crates().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The body of `fn name` in `src` (up to the next top-level `fn`).
fn body<'s>(src: &'s str, name: &str) -> &'s str {
    let at = src
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("fn {name}"));
    let rest = &src[at..];
    let end = rest[3..]
        .find("\nfn ")
        .or_else(|| rest[3..].find("\npub fn "))
        .map_or(rest.len(), |e| e + 3);
    &rest[..end]
}

fn callbacks(row: &MethodRow) -> Vec<Callback> {
    row.args
        .iter()
        .filter_map(|k| match k {
            ArgKind::Callback(c) => Some(*c),
            _ => None,
        })
        .collect()
}

fn row(method: &str) -> &'static MethodRow {
    perry_ui_hand_lookup(method)
        .or_else(|| perry_ui_lookup(method))
        .unwrap_or_else(|| panic!("row {method}"))
}

fn by_runtime(runtime: &str) -> Vec<&'static MethodRow> {
    PERRY_UI_TABLE
        .iter()
        .chain(PERRY_UI_INSTANCE_TABLE)
        .filter(|r| r.runtime == runtime)
        .collect()
}

/// `js_frame_tick` calls each onFrame callback with two values inside
/// `with_uncaught_trap`.
#[test]
fn onframe_row_matches_the_frame_tick() {
    let tick = body(&source("perry-runtime/src/frame.rs"), "js_frame_tick").to_string();
    let call = tick
        .find("js_closure_call2(")
        .expect("js_closure_call2 in js_frame_tick");
    let trap = tick.find("with_uncaught_trap").expect("with_uncaught_trap");
    assert!(trap < call);
    let cbs = callbacks(row("onFrame"));
    assert_eq!(cbs.len(), 1);
    assert_eq!(cbs[0].params, &[CbArg::Num, CbArg::Num]);
    assert!(cbs[0].reported);
    assert_eq!(row("onFrame").runtime, "js_on_frame_callback");
    assert_eq!(row("cancelFrame").args, &[ArgKind::Widget]);
}

/// Mouse rows: `pointer::fire` passes `Pointer::to_js()`, the record
/// `js_pointer_event_new` fills with four slots.
#[test]
fn pointer_rows_match_the_pointer_event() {
    let pointer = source("perry-ui/src/pointer.rs");
    assert!(body(&pointer, "fire").contains("pointer.to_js()"));
    assert!(body(&pointer, "to_js").contains("js_pointer_event_new("));
    let ev = source("perry-runtime/src/pointer_event.rs");
    let new = body(&ev, "js_pointer_event_new");
    let slots = new.matches("obj.set(").count();
    assert!(body(&pointer, "hover").contains("js::boolean("));
    for rt in [
        "perry_ui_widget_set_on_mouse_down",
        "perry_ui_widget_set_on_mouse_up",
        "perry_ui_widget_set_on_mouse_move",
    ] {
        for r in by_runtime(rt) {
            let cbs = callbacks(r);
            assert_eq!(cbs.len(), 1, "{}", r.method);
            match cbs[0].params {
                [CbArg::Record(keys)] => assert_eq!(keys.len(), slots, "{}", r.method),
                other => panic!("{}: {other:?}", r.method),
            }
        }
    }
    for r in by_runtime("perry_ui_widget_set_on_hover") {
        let cbs = callbacks(r);
        assert!(matches!(cbs[0].params, [CbArg::Either(ks)] if ks.contains(&CbArg::Bool)));
    }
}

/// Key rows: the key-down dispatch calls with three values, key-up with two.
#[test]
fn key_rows_match_the_key_dispatch() {
    let src = source("perry-ui/src/key_dispatch.rs");
    assert_eq!(src.matches("js_closure_call3(").count(), 2); // declaration + call
    assert_eq!(src.matches("js_closure_call2(").count(), 2);
    for (rt, n) in [
        ("perry_ui_widget_set_on_key_down", 3),
        ("perry_ui_app_set_on_key_down", 3),
        ("perry_ui_widget_set_on_key_up", 2),
        ("perry_ui_app_set_on_key_up", 2),
    ] {
        for r in by_runtime(rt) {
            assert_eq!(callbacks(r)[0].params.len(), n, "{}", r.method);
        }
    }
}

/// stateOnChange gets the value the program set; State and stateSet keep it.
#[test]
fn state_rows_match_the_reactive_update() {
    let src = source("perry-ui/src/reactive/update.rs");
    assert!(src.contains("js_closure_call1(closure_ptr, perry_ffi::JsThis::UNDEFINED, value)"));
    for r in by_runtime("perry_ui_state_on_change") {
        assert_eq!(callbacks(r)[0].params, &[CbArg::Held]);
    }
    for r in by_runtime("perry_ui_state_create") {
        assert_eq!(r.args[0], ArgKind::Held, "{}", r.method);
    }
    for r in by_runtime("perry_ui_state_set") {
        assert!(r.args.contains(&ArgKind::Held), "{}", r.method);
    }
}

/// Drag providers: the result goes through `call_for_string`, whose
/// `js_jsvalue_to_string` can run the program's `toString`.
#[test]
fn drag_rows_match_call_for_string() {
    let js = source("perry-ui/src/js.rs");
    assert!(body(&js, "call_for_string").contains("js_jsvalue_to_string("));
    assert!(source("perry-ui/src/drag_drop.rs").contains("call_for_string"));
    for rt in [
        "perry_ui_widget_set_drag_text",
        "perry_ui_widget_set_drag_file",
        "perry_ui_widget_set_drag_url",
    ] {
        for r in by_runtime(rt) {
            assert_eq!(callbacks(r)[0].result, CbResult::Text, "{}", r.method);
        }
    }
}

/// Wheel, pointer delta and lock lost: every backend keeps the callback in
/// the shared `perry_ui::pointer` and calls it from there with four, two
/// and no values, outside any trap (`js::call_with`, `js::run`).
#[test]
fn wheel_and_pointer_lock_rows_match_the_shared_pointer() {
    let ptr = source("perry-ui/src/pointer.rs");
    assert!(body(&ptr, "fire_wheel").contains("call_with(|| [dx, dy, x, y])"));
    assert!(body(&ptr, "fire_delta").contains("call_with(|| [dx, dy])"));
    assert!(body(&ptr, "lock_lost").contains(".run()"));
    let js = source("perry-ui/src/js.rs");
    assert!(!js.contains("with_uncaught_trap"));
    let resize = source("perry-ui/src/resize.rs");
    assert!(body(&resize, "resized").contains("call_with(|| [width, height])"));
    for backend in [
        "perry-ui-macos/src/pointer.rs",
        "perry-ui-gtk4/src/pointer.rs",
        "perry-ui-windows/src/pointer.rs",
        "perry-ui-apple/src/input/pointer.rs",
        "perry-ui-android/src/pointer.rs",
    ] {
        let src = source(backend);
        assert!(
            body(&src, "set_on_resize").contains("perry_ui::resize::listen("),
            "{backend}"
        );
        assert!(
            body(&src, "set_on_wheel").contains("Event::Wheel"),
            "{backend}"
        );
        assert!(
            body(&src, "set_on_pointer_delta").contains("pointer::set_on_delta(callback)"),
            "{backend}"
        );
    }
    let exports = source("perry-ui/src/exports/pointer.rs");
    assert!(exports.contains("$crate::pointer::set_on_lock_lost(callback)"));
    for (rt, n) in [
        ("perry_ui_widget_set_on_wheel", 4),
        ("perry_ui_app_set_on_pointer_delta", 2),
        ("perry_ui_app_set_on_pointer_lock_lost", 0),
        ("perry_ui_widget_set_on_resize", 2),
    ] {
        let rows = by_runtime(rt);
        assert!(!rows.is_empty(), "{rt}");
        for r in rows {
            let c = callbacks(r)[0];
            assert_eq!(c.params.len(), n, "{}", r.method);
            assert!(c.params.iter().all(|p| *p == CbArg::Num), "{}", r.method);
            assert_eq!(c.result, CbResult::Ignored, "{}", r.method);
            assert!(!c.reported, "{}", r.method);
        }
    }
}

/// Every callback position is an `f64` parameter of each definition of the
/// row's runtime entry, and no row is left without a declaration.
#[test]
fn every_callback_row_is_declared_and_passed_as_f64() {
    let mut files = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                if let Ok(s) = std::fs::read_to_string(&p) {
                    out.push((p, s));
                }
            }
        }
    }
    for d in std::fs::read_dir(crates()).unwrap().flatten() {
        let n = d.file_name().to_string_lossy().to_string();
        if n.starts_with("perry-ui") {
            walk(&d.path().join("src"), &mut files);
        }
    }
    walk(&crates().join("perry-runtime/src/web_ui"), &mut files);
    let mut checked = 0;
    for r in PERRY_UI_TABLE.iter().chain(PERRY_UI_INSTANCE_TABLE) {
        let recv = PERRY_UI_INSTANCE_TABLE.iter().any(|x| std::ptr::eq(x, r)) as usize;
        for (i, k) in r.args.iter().enumerate() {
            let ArgKind::Callback(_) = k else { continue };
            let needle = format!("extern \"C\" fn {}(", r.runtime);
            for (path, src) in &files {
                let mut rest = src.as_str();
                while let Some(at) = rest.find(&needle) {
                    let after = &rest[at + needle.len()..];
                    let sig = &after[..after.find(')').unwrap()];
                    let params: Vec<&str> = sig
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    let p = params
                        .get(i + recv)
                        .unwrap_or_else(|| panic!("{} in {path:?}: {sig}", r.method));
                    assert!(p.ends_with("f64"), "{} arg {i} in {path:?}: {p}", r.method);
                    checked += 1;
                    rest = after;
                }
            }
        }
    }
    assert!(checked > 100, "{checked}");
}

/// Button: every backend calls the press handler with no values, untrapped
/// (`Callback::run` / `action` / android `invoke0`).
#[test]
fn button_row_matches_the_press() {
    for (file, needle) in [
        ("perry-ui-gtk4/src/widgets/button.rs", "pressed.run()"),
        ("perry-ui-macos/src/widgets/button.rs", "pressed.run()"),
        ("perry-ui-windows/src/widgets/action.rs", "callback.run()"),
    ] {
        assert!(source(file).contains(needle), "{file}");
    }
    assert!(body(&source("perry-ui/src/js.rs"), "run").contains("js_closure_call0("));
    let cbs = callbacks(row("Button"));
    assert_eq!(cbs.len(), 1);
    assert!(cbs[0].params.is_empty());
    assert!(!cbs[0].reported);
}

/// WebView: the shared `perry_ui::webview` calls onShouldNavigate with the
/// URL and reads the answer's bits, onLoaded with the URL, onError with a
/// code and a message; every backend that has a web view goes through it.
#[test]
fn webview_row_matches_the_shared_page() {
    let page = source("perry-ui/src/webview/mod.rs");
    assert!(body(&page, "allows").contains(
        "js::accepts(callback.and_then(|callback| callback.call_with(|| [js::string(url)])))"
    ));
    assert!(body(&page, "loaded").contains("callback.call(|| js::string(url))"));
    assert!(body(&page, "failed").contains("callback.call_with(|| [code, js::string(message)])"));
    for b in ["android", "apple", "gtk4", "windows"] {
        let src = source(&format!("perry-ui-{b}/src/widgets/webview.rs"));
        assert!(!src.contains("js_closure_call"), "{b}");
    }
    let ArgKind::Config(keys) = row("WebView").args[0] else {
        panic!("WebView config")
    };
    let cb = |k: &str| match keys.iter().find(|(n, _)| *n == k).unwrap().1 {
        ArgKind::Callback(c) => c,
        other => panic!("{k}: {other:?}"),
    };
    assert_eq!(cb("onShouldNavigate").params, &[CbArg::Str]);
    assert_eq!(cb("onShouldNavigate").result, CbResult::Bits);
    assert_eq!(cb("onLoaded").params, &[CbArg::Str]);
    assert_eq!(cb("onError").params, &[CbArg::Num, CbArg::Str]);
    assert!(
        keys.iter()
            .all(|(_, k)| !matches!(k, ArgKind::Callback(c) if c.reported))
    );
}
