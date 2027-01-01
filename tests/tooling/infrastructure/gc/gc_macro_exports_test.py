#!/usr/bin/env python3
"""Regression coverage for #10389 through the runtime symbol scanner itself, and
for the evaluation of an `import()` target as a point where values move."""
import tempfile
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[4] / 'scripts/gc'))

from gc_root_dominance_check import (
    _scan, macro_generated_symbols, runtime_symbols, table_generated_symbols)

# The object is bound to its slot only after the call.
LATE_BIND = """define double @perry_fn_import__late() {
entry.0:
  %slot = alloca i64
  call void @js_shadow_frame_enter(i32 1)
  %obj = call ptr @js_object_alloc(i32 4)
  %ret = call double @CALLEE(i64 1, i64 2)
  store ptr %obj, ptr %slot
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  ret double %ret
}
"""


def moving_violations(callee):
    with tempfile.TemporaryDirectory() as tmp:
        module = Path(tmp) / "import.ll"
        module.write_text(LATE_BIND.replace("CALLEE", callee))
        return len(_scan([str(module)], True, "alloc")[0])


def main():
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "exports.rs"
        source.write_text('''macro_rules! regex_value {
    ($name:ident, $all:expr) => {
        #[no_mangle] pub extern "C" fn $name() {}
    };
}
regex_value!(js_string_replace_regex_fn, false);
regex_value!(js_string_replace_all_regex_fn, true);
wasm_export_call_shim!(js_wasm_export_call_0);
two_operand_value_entry!(
    /// An attributed multiline invocation.
    js_path_basename_ext_value => super::js_path_basename_ext, f64, KEEP);
counted_entry! {
    js_string_concat_parts_2 = 2,
}
macro_rules! export_list {
    ($consumer:ident) => { $consumer! {
        (js_node_export_sys_format, "format", thunk),
    } };
}
pub extern "C-unwind" fn js_literal_unwind() {}
fn body() {
    assert_eq!(js_decoy, 0);
}
''')
        expected = {"js_string_replace_regex_fn", "js_string_replace_all_regex_fn",
                    "js_wasm_export_call_0", "js_path_basename_ext_value",
                    "js_string_concat_parts_2", "js_node_export_sys_format"}
        assert macro_generated_symbols((tmp,)) == expected
        assert runtime_symbols((tmp,)) == expected | {"js_literal_unwind"}
        # Removing a macro call removes its symbol; a hard-coded set of names
        # would not pass this control.
        source.write_text(source.read_text().replace(
            "regex_value!(js_string_replace_regex_fn, false);", ""))
        assert "js_string_replace_regex_fn" not in runtime_symbols((tmp,))
    names = {"js_native_export_6e6574_4e6574", "js_native_value_6e6574_4e6574",
             "js_native_export_plain", "js_native_other_6e6574_4e6574"}
    with tempfile.TemporaryDirectory() as tmp:
        table = Path(tmp) / "table.rs"
        table.write_text('format!("js_native_export_{}_{}", a, b)')
        assert table_generated_symbols(names, table) == {"js_native_export_6e6574_4e6574"}
        table.write_text("")
        assert table_generated_symbols(names, table) == set()
    assert moving_violations("js_module_dynamic_import_evaluate") == 1
    assert moving_violations("js_module_no_such_helper") == 0
    print("GC macro export regression: inline, multiline and unwind symbols visible; indented assertions excluded")


if __name__ == "__main__":
    main()
