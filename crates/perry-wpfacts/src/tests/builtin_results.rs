//! A builtin's result holds every value the builtin can return: a described
//! one its exact kinds, an undescribed one any value, never "a primitive or
//! a container of primitives".
use super::*;

const PRE: &str = "import os from \"node:os\";\nimport path from \"node:path\";\n\
    import { createRequire } from \"node:module\";\n\
    const b: any = Buffer.from([1, 2, 3, 4, 5, 6, 7, 8]);\n\
    function iterator(..._: any[]): any { return (arguments as any)[Symbol.iterator]; }\n\
    function getter(this: any, _: any): any {\n\
      \"use strict\";\n\
      return (Object.getOwnPropertyDescriptor(arguments, \"callee\") as any).get;\n\
    }\n\
    function raw(s: any, ..._: any[]): any { return s.raw; }\n\
    class H { v: any = \"\"; }\nconst h = new H();\n";

/// The kinds a field holds that starts as a String and is given `expr`.
fn of(expr: &str) -> String {
    let pf = facts(&format!("{PRE}h.v = {expr};\nconsole.log(h.v);\n"));
    let d = pf.dump_text();
    let line = d.lines().find(|l| l.contains(" F v "));
    let line = line.unwrap_or_else(|| panic!("no field v\n{d}"));
    let kind = line.split(" kind=").nth(1).expect("a kind");
    kind.split(' ').next().unwrap_or_default().to_owned()
}

const PRIMITIVES_OR_BOX: &str = "num|str|bool|null|undef|bigint|symbol|builtin*1";
const PRIMITIVES: &str = "num|str|bool|null|undef|bigint|symbol";

/// Node lib/buffer.js, lib/internal/buffer.js: each method's one result
/// type.
#[test]
fn a_buffer_method_returns_what_its_declaration_says() {
    for call in [
        "readInt8(0)",
        "readUInt32LE(0)",
        "readIntBE(0, 3)",
        "readDoubleLE(0)",
        "writeUInt16BE(1, 0)",
        "writeUIntLE(1, 0, 3)",
        "write(\"a\")",
        "utf8Write(\"a\")",
        "compare(b)",
        "copy(b)",
        "indexOf(1)",
    ] {
        assert_eq!(of(&format!("b.{call}")), "num|str", "{call}");
    }
    assert_eq!(of("b.readBigInt64LE(0)"), "str|bigint");
    assert_eq!(of("b.hexSlice(0)"), "str");
    assert_eq!(of("b.equals(b)"), "str|bool");
    assert_eq!(of("b.includes(1)"), "str|bool");
}

/// The kinds of field `h.v`, a String the hook of `o` replaces with a
/// Number, after `call`.
fn hooked(o: &str, call: &str) -> String {
    let pf = facts(&format!(
        "{PRE}const n = Buffer.alloc(8);\nconst o: any = {o};\n\
         try {{ {call}; }} catch {{}}\nconsole.log(h.v);\n"
    ));
    let d = pf.dump_text();
    let line = d.lines().find(|l| l.contains(" F v ")).expect("field v");
    let kind = line.split(" kind=").nth(1).expect("a kind");
    kind.split(' ').next().unwrap_or_default().to_owned()
}

/// Node lib/buffer.js, lib/internal/buffer.js, lib/internal/errors.js: what
/// each method runs of an argument that is an object. A coerced one runs its
/// `valueOf`; a rejected one is named by its `constructor`; a BigInt
/// writer's value out of range is formatted by `util.inspect`, with the
/// hooks of the values it holds.
#[test]
fn a_buffer_method_runs_the_hooks_of_its_arguments() {
    let value_of = "{ valueOf() { h.v = 1; return 1; } }";
    for call in [
        "b.writeInt8(o, 0)",
        "b.writeBigInt64LE(o, 0)",
        "b.readIntLE(0, o)",
        "b.writeUIntBE(1, 0, o)",
        "b.indexOf(\"a\", o)",
        "b.includes(\"a\", 0, 8, o)",
        "b.write(\"a\", 0, 1, o)",
        "b.copy(n, o)",
        "b.hexSlice(o)",
    ] {
        assert_eq!(hooked(value_of, call), "num|str", "{call}");
    }
    for call in ["b.readInt8(o)", "b.equals(o)", "b.writeInt8(1, o)"] {
        assert_eq!(hooked(value_of, call), "str", "{call}");
        let named = "{ constructor: { get name() { h.v = 1; return \"N\"; } } }";
        assert_eq!(hooked(named, call), "num|str", "{call}");
    }
    let nested = "{ valueOf() { return 2n ** 70n; }, a: { \
         [Symbol.for(\"nodejs.util.inspect.custom\")]() { h.v = 1; return \"c\"; } } }";
    assert_eq!(hooked(nested, "b.writeBigInt64LE(o, 0)"), "num|str");
    assert_eq!(hooked(nested, "b.writeInt8(o, 0)"), "str");
}

/// `Buffer.prototype.toJSON` returns `{ type, data }`, `data` an Array of
/// Numbers.
#[test]
fn a_buffers_json_data_is_an_array() {
    // The array, and the absent value a named read of the object may give.
    assert_eq!(of("[1, 2]"), "str|builtin*1");
    assert_eq!(of("b.toJSON().data"), "str|undef|builtin*1");
    assert_eq!(of("b.toJSON().type"), "str|undef");
}

/// A method called with a spread argument, whose operands are not told
/// apart, may return a view (23.2.3.30).
#[test]
fn a_spread_call_of_a_view_method_is_not_a_box_of_primitives() {
    let got = of("new Uint8Array(4).subarray(...[0, 1])");
    assert_ne!(got, PRIMITIVES_OR_BOX);
    assert_ne!(got, PRIMITIVES);
}

/// 23.2.3.34 and 23.2.3.31: a String.
#[test]
fn a_typed_arrays_text_is_a_string() {
    for call in ["toString()", "toLocaleString()"] {
        assert_eq!(of(&format!("new Uint8Array(4).{call}")), "str", "{call}");
    }
}

/// 10.4.4.6 steps 7 and 8: the own `@@iterator` of an arguments object is a
/// function, and so is the getter of its `callee` in strict code.
#[test]
fn the_functions_an_arguments_object_holds_are_no_undefined() {
    for call in ["iterator(1)", "getter(1)"] {
        let got = of(call);
        assert_ne!(got, "str|undef", "{call}");
        assert_ne!(got, "str", "{call}");
    }
}

/// Node lib/internal/modules/helpers.js: `require.resolve.paths` returns
/// `null` or an Array of Strings.
#[test]
fn resolve_paths_returns_null_or_an_array() {
    let got = of("createRequire(import.meta.url).resolve.paths(\"x\")");
    assert_eq!(got, "str|null|builtin*1");
}

/// `os.cpus()` holds records that hold a record, a template object an Array
/// under `raw`; `path.parse` holds Strings alone.
#[test]
fn a_container_of_containers_holds_them_under_a_named_key() {
    assert_eq!(of("os.cpus()[0].times"), PRIMITIVES_OR_BOX);
    assert_eq!(of("raw`a${1}b`"), PRIMITIVES_OR_BOX);
    assert_eq!(of("(path.parse(\"/a/b\") as any).dir"), PRIMITIVES);
}

/// 20.1.3.7: ToObject of the receiver.
#[test]
fn object_value_of_a_primitive_is_its_wrapper() {
    assert_eq!(of("Object.prototype.valueOf.call(5)"), "str|builtin*1");
}

/// A member a prototype declares as an accessor or a primitive is no
/// method: the call reads it and throws (13.3.6.2 EvaluateCall, 7.3.14 Call
/// step 2), under a symbol key as under a String.
#[test]
fn a_member_that_is_no_method_returns_nothing() {
    for view in ["new Uint8Array(4)", "b", "new ArrayBuffer(4)"] {
        for key in ["byteLength", "[Symbol.toStringTag]", "[Symbol.toPrimitive]"] {
            let key = key
                .strip_prefix('[')
                .map_or(format!(".{key}"), |k| format!("[{k}"));
            assert_eq!(of(&format!("({view} as any){key}()")), "str", "{view}{key}");
        }
    }
    assert_eq!(of("(new Date(0) as any)[Symbol.iterator]()"), "str");
    assert_eq!(
        of("new Date(0)[Symbol.toPrimitive](\"number\")"),
        PRIMITIVES
    );
}

/// The own `@@iterator` of an `arguments` object is under a symbol key: an
/// index read holds the arguments alone.
#[test]
fn an_index_of_arguments_is_no_iterator() {
    assert_eq!(
        of("(function (_: number): any { return arguments[_]; })(1)"),
        "num|str|undef"
    );
}
