//! `js_closure_call{N}_text`: the per-arity closure entries for a call site
//! that names its callee. A value that is not callable throws
//! `TypeError: <callee> is not a function`; every other value is the plain
//! `js_closure_call{N}` call, so the name costs a successful call one extra
//! header validation and nothing else.

use super::*;
use crate::closure::JsThis;

/// Define `js_closure_call{N}_text(closure, this, a0.., callee_text)`.
///
/// `callee_text` is null or a static NUL-terminated string. The entry follows
/// its plain sibling's ABI: `extern "C"` under `panic = "abort"` (#8479),
/// `extern "C-unwind"` where JS throws unwind as Rust panics.
macro_rules! closure_call_text_entry {
    ($entry:ident, $plain:ident; $($a:ident),*) => {
        #[cfg(panic = "abort")]
        closure_call_text_entry!(@define "C", $entry, $plain; $($a),*);
        #[cfg(not(panic = "abort"))]
        closure_call_text_entry!(@define "C-unwind", $entry, $plain; $($a),*);
    };
    (@define $abi:literal, $entry:ident, $plain:ident; $($a:ident),*) => {
        #[unsafe(no_mangle)]
        pub extern $abi fn $entry(
            closure: *const ClosureHeader,
            this: JsThis
            $(, $a: f64)*,
            callee_text: *const std::ffi::c_char,
        ) -> f64 {
            if crate::closure::closure_info(closure).is_none() {
                return dispatch_proxy_callee_or_throw_named(closure, this, &[$($a),*], callee_text);
            }
            $plain(closure, this $(, $a)*)
        }
    };
}

closure_call_text_entry!(js_closure_call0_text, js_closure_call0; );
closure_call_text_entry!(js_closure_call1_text, js_closure_call1; a0);
closure_call_text_entry!(js_closure_call2_text, js_closure_call2; a0, a1);
closure_call_text_entry!(js_closure_call3_text, js_closure_call3; a0, a1, a2);
closure_call_text_entry!(js_closure_call4_text, js_closure_call4; a0, a1, a2, a3);
closure_call_text_entry!(js_closure_call5_text, js_closure_call5; a0, a1, a2, a3, a4);
closure_call_text_entry!(js_closure_call6_text, js_closure_call6; a0, a1, a2, a3, a4, a5);
closure_call_text_entry!(js_closure_call7_text, js_closure_call7; a0, a1, a2, a3, a4, a5, a6);
closure_call_text_entry!(js_closure_call8_text, js_closure_call8; a0, a1, a2, a3, a4, a5, a6, a7);
closure_call_text_entry!(js_closure_call9_text, js_closure_call9; a0, a1, a2, a3, a4, a5, a6, a7, a8);
closure_call_text_entry!(js_closure_call10_text, js_closure_call10; a0, a1, a2, a3, a4, a5, a6, a7, a8, a9);
closure_call_text_entry!(js_closure_call11_text, js_closure_call11; a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10);
closure_call_text_entry!(js_closure_call12_text, js_closure_call12; a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11);
closure_call_text_entry!(js_closure_call13_text, js_closure_call13; a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12);
closure_call_text_entry!(js_closure_call14_text, js_closure_call14; a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13);
closure_call_text_entry!(js_closure_call15_text, js_closure_call15; a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14);
closure_call_text_entry!(js_closure_call16_text, js_closure_call16; a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15);
