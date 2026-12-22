/// Check if a string is a valid JavaScript identifier
pub(crate) fn is_valid_identifier(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let mut chars = s.chars();
    let first = chars.next().unwrap();
    if !first.is_alphabetic() && first != '_' && first != '$' {
        return false;
    }
    chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

/// Generate a short variable name from a counter value.
///
/// Produces: a, b, ..., z, A, ..., Z, aa, ab, ..., az, aA, ..., aZ, ba, ...
/// Uses bijective base-52 encoding (a-z, A-Z).
pub(crate) fn gen_short_name(n: usize) -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let base = CHARS.len(); // 52
    let mut result = Vec::new();
    let mut val = n;
    loop {
        result.push(CHARS[val % base] as char);
        if val < base {
            break;
        }
        val = val / base - 1;
    }
    result.reverse();
    result.into_iter().collect()
}

/// Check if a string is a JavaScript reserved word.
pub(crate) fn is_js_reserved(s: &str) -> bool {
    matches!(
        s,
        "do" | "if"
            | "in"
            | "for"
            | "let"
            | "new"
            | "try"
            | "var"
            | "case"
            | "else"
            | "enum"
            | "null"
            | "this"
            | "true"
            | "void"
            | "with"
            | "break"
            | "catch"
            | "class"
            | "const"
            | "false"
            | "super"
            | "throw"
            | "while"
            | "yield"
            | "delete"
            | "export"
            | "import"
            | "return"
            | "switch"
            | "typeof"
            | "default"
            | "extends"
            | "finally"
            | "continue"
            | "debugger"
            | "function"
            | "arguments"
            | "instanceof"
            | "of"
    )
}

/// JS definitions of the runtime helpers HIR lowering calls by name. A module
/// defines the ones it references at its top, so each is bound where it runs.
pub(crate) const RUNTIME_HELPERS: &[(&str, &str)] = &[
    (
        "js_to_property_key",
        "function js_to_property_key(k) { return Reflect.ownKeys({ [k]: 0 })[0]; }\n",
    ),
    (
        "js_object_literal_to_property_key",
        "function js_object_literal_to_property_key(k) { return Reflect.ownKeys({ [k]: 0 })[0]; }\n",
    ),
    (
        "requireObjectCoercible",
        "function requireObjectCoercible(v) { if (v == null) throw new TypeError(\"Cannot destructure '\" + v + \"' as it is \" + v + \".\"); return v; }\n",
    ),
    (
        "js_object_define_accessor",
        "function js_object_define_accessor(o, k, g, s) { const d = { enumerable: true, configurable: true }; if (g !== undefined) d.get = g; if (s !== undefined) d.set = s; Object.defineProperty(o, k, d); }\n",
    ),
    (
        "js_object_literal_define",
        "function js_object_literal_define(o, k, v) { Object.defineProperty(o, k, { value: v, writable: true, enumerable: true, configurable: true }); }\n",
    ),
    (
        "js_object_literal_set_prototype",
        "function js_object_literal_set_prototype(o, v) { if (v === null || typeof v === \"object\" || typeof v === \"function\") Object.setPrototypeOf(o, v); }\n",
    ),
    (
        "js_object_literal_spread",
        "function js_object_literal_spread(o, src) { if (src == null) return; const from = Object(src); for (const k of Reflect.ownKeys(from)) { if (Object.prototype.propertyIsEnumerable.call(from, k)) Object.defineProperty(o, k, { value: from[k], writable: true, enumerable: true, configurable: true }); } }\n",
    ),
    (
        "js_process_exit_code_set",
        "function js_process_exit_code_set(v) { if (typeof process !== \"undefined\") process.exitCode = v; return v; }\n",
    ),
];
