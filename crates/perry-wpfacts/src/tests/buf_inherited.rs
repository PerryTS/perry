//! R-BUF-INHERITED (GLTFSEED1): an ArrayBuffer, SharedArrayBuffer or
//! DataView owns no property (ECMA-262 25.1.4.1, 25.2.2.1, 25.3.2.1:
//! internal slots only), so a member its prototype does not own is its
//! realm chain's (`Object.prototype`, 20.1.3) or absent.
//! `Object.prototype.toLocaleString` (20.1.3.5) invokes `this.toString()`
//! and uses no argument; `valueOf` (20.1.3.7) and `toString` (20.1.3.6) use
//! none either. Before the rule such a call handed its arguments to code
//! the solver does not model ("buffer method argument"; three.js
//! GLTFLoader, ladder g06 and a14: `Array.prototype.toLocaleString` on a
//! glTF ArrayBuffer element hands the promise reject function). A program
//! store under the key is called as it is.
use super::*;

/// Every STOP block (a ⊤ creation) of a facts-only solve of `src`.
fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// `b.<call>` with a program function as the argument.
fn prog(make: &str, call: &str) -> String {
    format!(
        "class G {{ v = 1; }}
        const g = new G();
        const f = function (x: any) {{ g.v = x; }};
        const b: any = {make};
        console.log({call});
        console.log(g.v);"
    )
}

/// RED before R-BUF-INHERITED: `toLocaleString(f)` on an ArrayBuffer.
#[test]
fn array_buffer_to_locale_string_hands_nothing() {
    let stops = stop_blocks(&prog("new ArrayBuffer(8)", "b.toLocaleString(f)"));
    assert!(stops.is_empty(), "{stops:#?}");
}

/// RED before: `valueOf(f)` and `toString(f)` on a DataView.
#[test]
fn data_view_value_of_and_to_string_hand_nothing() {
    let stops = stop_blocks(&prog(
        "new DataView(new ArrayBuffer(8))",
        "b.valueOf(f), b.toString(f)",
    ));
    assert!(stops.is_empty(), "{stops:#?}");
}

/// RED before: `toLocaleString(f)` on a SharedArrayBuffer.
#[test]
fn shared_array_buffer_to_locale_string_hands_nothing() {
    let stops = stop_blocks(&prog("new SharedArrayBuffer(8)", "b.toLocaleString(f)"));
    assert!(stops.is_empty(), "{stops:#?}");
}

/// KEEP: a member the buffer's own prototype declares keeps its model
/// (`slice` converts its arguments: ToPrimitive of a function runs no
/// program code here) and stays free of unknowns.
#[test]
fn array_buffer_own_member_unchanged() {
    let stops = stop_blocks(&prog("new ArrayBuffer(8)", "b.slice(0, 4).byteLength"));
    assert!(stops.is_empty(), "{stops:#?}");
}
