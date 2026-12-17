//! RegExp `@@replace` over exec result objects (named groups, user `exec`)
//! keeps its per-result values in native cells: no scratch array per call,
//! per match or per replacer call.
use super::tests::make_string;
use super::*;

fn regexp(pattern: &str, flags: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let pattern = scope.root_string_ptr(make_string(pattern));
    let flags = scope.root_string_ptr(make_string(flags));
    let re = pattern.with_const_ptr(|p| flags.with_const_ptr(|f| js_regexp_new(p, f)));
    crate::value::js_nanbox_pointer(re as i64)
}

fn replace(subject: f64, re: f64, replacement: f64) -> String {
    let out = super::perex_replace::js_string_replace_js(subject, re, replacement);
    string_as_str(crate::value::js_nanbox_get_pointer(out) as *const StringHeader).into_owned()
}

fn string(s: &str) -> f64 {
    crate::value::js_nanbox_string(make_string(s) as i64)
}

fn arena_bytes_during<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = crate::arena::arena_in_use_bytes();
    let result = f();
    (
        result,
        crate::arena::arena_in_use_bytes().saturating_sub(before),
    )
}

/// The general path's argument cells are reset per result: an unset capture
/// of one match never shows the previous match's value.
#[test]
fn general_replace_callback_does_not_carry_a_capture_between_matches() {
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = crate::gc::RuntimeHandleScope::new();
    let re = scope.root_nanbox_f64(regexp("(?<x>a)|(?<y>b)", "g"));
    let subject = scope.root_nanbox_f64(string("aba"));
    let replacer = scope.root_nanbox_f64(crate::dyn_eval::dyn_function_from_strings(&[
        "m".to_string(),
        "p1".to_string(),
        "p2".to_string(),
        "i".to_string(),
        "s".to_string(),
        "g".to_string(),
        "return '<' + String(p1) + ',' + String(p2) + ',' + i + ',' + g.x + '>';".to_string(),
    ]));
    let before = super::perex_replace_direct::direct_replaces();
    let out = replace(
        subject.get_nanbox_f64(),
        re.get_nanbox_f64(),
        replacer.get_nanbox_f64(),
    );
    assert_eq!(
        super::perex_replace_direct::direct_replaces(),
        before,
        "named groups must take the exec-result path, or this test proves nothing"
    );
    assert_eq!(
        out,
        "<a,undefined,0,a><undefined,b,1,undefined><a,undefined,2,a>"
    );
}

/// A named-group replace that finds no match allocates nothing on the GC
/// heap: the results list is created by the first result only.
#[test]
fn general_replace_without_a_match_allocates_nothing() {
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = crate::gc::RuntimeHandleScope::new();
    let re = scope.root_nanbox_f64(regexp("(?<q>a)b", ""));
    let subject = scope.root_nanbox_f64(string("aaaaaaaa"));
    let replacement = scope.root_nanbox_f64(string("x"));
    let first = replace(
        subject.get_nanbox_f64(),
        re.get_nanbox_f64(),
        replacement.get_nanbox_f64(),
    );
    assert_eq!(first, "aaaaaaaa");
    let (_, bytes) = arena_bytes_during(|| {
        for _ in 0..64 {
            super::perex_replace::js_string_replace_js(
                subject.get_nanbox_f64(),
                re.get_nanbox_f64(),
                replacement.get_nanbox_f64(),
            );
        }
    });
    assert_eq!(
        bytes, 0,
        "a replace without a match allocated {bytes} bytes"
    );
}
