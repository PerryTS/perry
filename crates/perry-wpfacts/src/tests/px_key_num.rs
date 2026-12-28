//! Rule PX-KEY-NUM (ECMA-262 10.5.5-10.5.10: a Proxy trap gets the property
//! key P itself; 7.1.19 ToPropertyKey of a Number is its ToString,
//! 6.1.6.1.20, a canonical numeric String): the key a Number-keyed access
//! passes a trap is a String of the Number key's names, never a Symbol and
//! never a name such as "length" or "join".
use super::*;

const PRE: &str = r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
const i: number = Math.floor(Math.random() * 2);
"#;

/// `src`'s site `payload.n` (the line marked LOOKUP_N) is proven unless
/// `payload` reached unknown code.
fn lookup(src: &str, proven: bool, cfg: FactsConfig) -> Result<(), String> {
    let at = src.find("// LOOKUP_N").expect("named site");
    let line = src[..at].rfind('\n').map_or(0, |p| p + 1) as u32;
    // Generators are lowered to their step closures first, as in a compile.
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = foreign_code(perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers"));
    perry_transform::transform_generators(&mut hir);
    let mut cfg = cfg;
    cfg.max_work.get_or_insert(50_000_000);
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| !s.is_call && s.key == "n" && (line..at as u32).contains(&s.byte_offset))
        .collect();
    if sites.is_empty() {
        return Err(format!("missing LOOKUP_N\n{src}"));
    }
    if sites
        .iter()
        .any(|s| !matches!(s.verdict, Verdict::No(_)) != proven)
    {
        return Err(format!(
            "LOOKUP_N expected proven={proven}: {:?}\n{src}",
            sites.iter().map(|s| &s.verdict).collect::<Vec<_>>()
        ));
    }
    Ok(())
}

/// `px` = `new Proxy(t, { h })`, then `op`.
pub(super) fn site_with(
    t: &str,
    h: &str,
    op: &str,
    proven: bool,
    cfg: FactsConfig,
) -> Result<(), String> {
    let src = format!(
        "{PRE}const px: any = new Proxy({t}, {{ {h} }});\n{op}\nconsole.log(payload.n); // LOOKUP_N\n"
    );
    lookup(&src, proven, cfg)
}

pub(super) fn site(t: &str, h: &str, op: &str, proven: bool) -> Result<(), String> {
    site_with(t, h, op, proven, FactsConfig::default())
}

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("px_key_num".into()),
        ..FactsConfig::default()
    }
}

/// Every failed case of a test, at once.
pub(super) fn all(cases: Vec<(&str, Result<(), String>)>) {
    let bad: Vec<String> = cases
        .into_iter()
        .filter_map(|(name, r)| r.err().map(|e| format!("== {name}: {e}")))
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `get( t, k )` that hands `payload` out when `k` passes `test`.
pub(super) fn get_if(test: &str) -> String {
    format!("get(t: any, k: any) {{ if ({test}) {{ external(payload); }} return undefined; }}")
}

/// A Number key is no name and no Symbol: `px[i]` and `px[0.5]` pass the
/// get trap a String no non-numeric constant equals.
#[test]
fn number_key_is_no_name_and_no_symbol() {
    let ops = [
        "console.log(px[i]);",
        "console.log(px[i + 0.5]);",
        "console.log(px[i]());",
    ];
    let mut cases = Vec::new();
    for op in ops {
        cases.push((
            "length",
            site("[1, 2]", &get_if("k === \"length\""), op, true),
        ));
        cases.push(("join", site("[1, 2]", &get_if("k === \"join\""), op, true)));
        cases.push((
            "typeof symbol",
            site("[1, 2]", &get_if("typeof k === \"symbol\""), op, true),
        ));
        cases.push((
            "typeof not string",
            site("[1, 2]", &get_if("typeof k !== \"string\""), op, true),
        ));
    }
    all(cases);
}

/// The key is a String (typeof "string"), and it may be each numeric name:
/// a digit string, "NaN", "Infinity", "-Infinity", an exponent form.
#[test]
fn number_key_is_a_numeric_string() {
    let op = "console.log(px[i]);";
    let mut cases = Vec::new();
    for name in [
        "0",
        "1",
        "17",
        "0.5",
        "-1",
        "1e+21",
        "1e-7",
        "NaN",
        "Infinity",
        "-Infinity",
    ] {
        let h = get_if(&format!("k === \"{name}\""));
        cases.push((name, site("[1, 2]", &h, op, false)));
    }
    cases.push((
        "typeof string",
        site("[1, 2]", &get_if("typeof k === \"string\""), op, false),
    ));
    cases.push((
        "typeof number",
        site("[1, 2]", &get_if("typeof k === \"number\""), op, true),
    ));
    // The trap's `k` handed on is that String (the read also holds what
    // the forward reads, the target's elements: Strings here).
    let h = "get(t: any, k: any) { return k; }";
    let op = "const v: any = px[i]; if (typeof v === \"string\") { external(payload); }";
    cases.push((
        "returned key is a string",
        site("[\"a\", \"b\"]", h, op, false),
    ));
    let op = "const v: any = px[i]; if (typeof v === \"number\") { external(payload); }";
    cases.push((
        "returned key is no number",
        site("[\"a\", \"b\"]", h, op, true),
    ));
    all(cases);
}

/// A computed read under the trap's key is an element read of the target,
/// not a read of every member of its chain: `t[k]` and
/// `Reflect.get( t, k, r )` under a Number key give no Array.prototype
/// method.
#[test]
fn number_key_reads_elements_in_the_trap() {
    let fn_out = "const v: any = px[i]; if (typeof v === \"function\") { external(payload); }";
    let mut cases = Vec::new();
    for h in [
        "get(t: any, k: any) { return t[k]; }",
        "get(t: any, k: any, r: any) { return Reflect.get(t, k, r); }",
        "get(t: any, k: any, r: any) { if (t[k] === undefined) { return t[0]; } return Reflect.get(t, k, r); }",
    ] {
        cases.push((h, site("[1, 2]", h, fn_out, true)));
        // An element that is a function is read.
        cases.push((h, site("[1, (x: any) => x]", h, fn_out, false)));
        // A String key that names a method still reads it.
        let named = "const m: string = i ? \"join\" : \"x\"; const v: any = px[m]; if (typeof v === \"function\") { external(payload); }";
        cases.push((h, site("[1, 2]", h, named, false)));
    }
    all(cases);
}

/// A computed key gives the trap its key per value: a String constant is
/// itself, a Symbol itself, a Number its text; `undefined`, `null`, a
/// Boolean, a BigInt and an object some String or Symbol.
#[test]
fn computed_key_reaches_the_trap_per_value() {
    let len = get_if("k === \"length\"");
    let join = get_if("k === \"join\"");
    let sym = get_if("typeof k === \"symbol\"");
    let str_key = "const m: string = i ? \"join\" : \"x\"; console.log(px[m]);";
    let sym_key = "const s: any = i ? Symbol.iterator : Symbol.asyncIterator; console.log(px[s]);";
    let mixed = "const m: any = i ? \"join\" : 3; console.log(px[m]);";
    let mut cases = vec![
        (
            "string key is itself",
            site("[1, 2]", &join, str_key, false),
        ),
        (
            "string key is no other name",
            site("[1, 2]", &len, str_key, true),
        ),
        (
            "string key is no symbol",
            site("[1, 2]", &sym, str_key, true),
        ),
        (
            "symbol key is a symbol",
            site("[1, 2]", &sym, sym_key, false),
        ),
        ("symbol key is no name", site("[1, 2]", &len, sym_key, true)),
        (
            "string or number: the string",
            site("[1, 2]", &join, mixed, false),
        ),
        (
            "string or number: no other name",
            site("[1, 2]", &len, mixed, true),
        ),
        (
            "string or number: the number",
            site("[1, 2]", &get_if("k === \"3\""), mixed, false),
        ),
    ];
    for key in [
        "undefined",
        "null",
        "true",
        "10n",
        "{ toString() { return \"length\"; } }",
    ] {
        let op = format!("const m: any = i ? {key} : 3; console.log(px[m]);");
        cases.push((key, site("[1, 2]", &len, &op, false)));
    }
    all(cases);
}

/// Every trap that takes P of an access gets the same key: `has`, `set`,
/// `deleteProperty`, `getOwnPropertyDescriptor`. (`Object.defineProperty`
/// under a computed key carries no key node: its trap keeps any String or
/// Symbol.)
#[test]
fn every_keyed_trap_gets_the_numeric_string() {
    let t = "[1, 2]";
    let trap = |sig: &str, test: &str, ret: &str| {
        format!("{sig} {{ if ({test}) {{ external(payload); }} return {ret}; }}")
    };
    let mut cases = Vec::new();
    for (name, test, proven) in [
        ("length", "k === \"length\"", true),
        ("symbol", "typeof k === \"symbol\"", true),
        ("zero", "k === \"0\"", false),
    ] {
        cases.push((
            name,
            site(
                t,
                &trap("has(t: any, k: any)", test, "true"),
                "console.log(i in px);",
                proven,
            ),
        ));
        cases.push((
            name,
            site(
                t,
                &trap("set(t: any, k: any, v: any, r: any)", test, "true"),
                "px[i] = 3;",
                proven,
            ),
        ));
        cases.push((
            name,
            site(
                t,
                &trap("deleteProperty(t: any, k: any)", test, "true"),
                "delete px[i];",
                proven,
            ),
        ));
        cases.push((
            name,
            site(
                t,
                &trap(
                    "getOwnPropertyDescriptor(t: any, k: any)",
                    test,
                    "undefined",
                ),
                "console.log(Object.getOwnPropertyDescriptor(px, i as any));",
                proven,
            ),
        ));
    }
    all(cases);
}

/// A constant index is the key of its decimal digits (7.1.19): `px[0] = v`
/// and `px[0]` pass the trap "0", no other index and no name.
#[test]
fn constant_index_reaches_the_trap_as_its_digits() {
    let set = |test: &str| {
        format!(
            "set(t: any, k: any, v: any, r: any) {{ if ({test}) {{ external(payload); }} return true; }}"
        )
    };
    let mut cases = Vec::new();
    for op in ["px[0] = 3;", "function f(q: any) { q[0] = 3; } f(px);"] {
        cases.push((
            "store: the digits",
            site("[1, 2]", &set("k === \"0\""), op, false),
        ));
        cases.push((
            "store: no other index",
            site("[1, 2]", &set("k === \"1\""), op, true),
        ));
        cases.push((
            "store: no name",
            site("[1, 2]", &set("k === \"length\""), op, true),
        ));
        cases.push((
            "store: no symbol",
            site("[1, 2]", &set("typeof k === \"symbol\""), op, true),
        ));
    }
    for op in [
        "console.log(px[0]);",
        "function f(q: any) { return q[0]; } console.log(f(px));",
    ] {
        cases.push((
            "read: the digits",
            site("[1, 2]", &get_if("k === \"0\""), op, false),
        ));
        cases.push((
            "read: no name",
            site("[1, 2]", &get_if("k === \"length\""), op, true),
        ));
        cases.push((
            "read: no symbol",
            site("[1, 2]", &get_if("typeof k === \"symbol\""), op, true),
        ));
    }
    all(cases);
}

/// An array-like native on the Proxy passes integer indices:
/// `Array.prototype.push.call( px, v )` Sets an index and `length`.
#[test]
fn array_native_index_reaches_the_trap_as_a_numeric_string() {
    let op = "Array.prototype.push.call(px, 7);";
    let set = |test: &str| {
        format!(
            "set(t: any, k: any, v: any, r: any) {{ if ({test}) {{ external(payload); }} return true; }}"
        )
    };
    all(vec![
        (
            "constructor",
            site("[1, 2]", &set("k === \"constructor\""), op, true),
        ),
        (
            "symbol",
            site("[1, 2]", &set("typeof k === \"symbol\""), op, true),
        ),
        ("index", site("[1, 2]", &set("k === \"2\""), op, false)),
        (
            "length",
            site("[1, 2]", &set("k === \"length\""), op, false),
        ),
    ]);
}

/// Negative control `PERRY_FACTS_SABOTAGE=px_key_num`: the trap gets any
/// String or Symbol again.
#[test]
fn number_key_sabotage() {
    let op = "console.log(px[i]);";
    all(vec![
        (
            "length",
            site_with("[1, 2]", &get_if("k === \"length\""), op, false, sabotage()),
        ),
        (
            "symbol",
            site_with(
                "[1, 2]",
                &get_if("typeof k === \"symbol\""),
                op,
                false,
                sabotage(),
            ),
        ),
        (
            "elements",
            site_with(
                "[1, 2]",
                "get(t: any, k: any) { return t[k]; }",
                "const v: any = px[i]; if (typeof v === \"function\") { external(payload); }",
                false,
                sabotage(),
            ),
        ),
    ]);
}

/// The get trap of three.js TSL `getProxyParameters` with its recursive
/// `nodeObject` (a run per call: rule R-GATE-CALLEE): `@@iterator` gives
/// a generator, a key the target lacks the next positional value. `use`
/// reads the Proxy.
fn tsl(use_: &str) -> String {
    format!(
        r#"
declare function external(x: unknown): void;
class Payload {{ n = 1; }}
const payload = new Payload();
class N {{ p: any = payload; tag(): string {{ return "N"; }} }}
function getValueType(v: any): any {{ if (v === undefined || v === null) return null; const t = typeof v; if (v instanceof N) return "node"; if (t === "function") return "shader"; if (t === "number") return "float"; return t; }}
const ShaderNodeObject = function (obj: any, altType: any = null): any {{ const type = getValueType(obj); if (type === "node") return obj; else if (type === "float") return nodeObject(new N()); else if (type === "shader") return obj; return obj; }};
const nodeObject = (val: any, altType: any = null): any => ShaderNodeObject(val, altType);
function proxyParams(params: any[]): any {{
  let index = 0;
  return new Proxy(params, {{
    get: (target: any, property: any, receiver: any): any => {{
      let value: any;
      if (property === "length") {{ value = params.length; return value; }}
      if (Symbol.iterator === property) {{
        value = function* () {{ for (const inputNode of params) {{ yield nodeObject(inputNode); }} }};
      }} else {{
        if (params.length > 0) {{
          if (Object.getPrototypeOf(params[0]) === Object.prototype) {{
            const objectTarget = params[0];
            if (objectTarget[property] === undefined) value = objectTarget[index++]; else value = Reflect.get(objectTarget, property, receiver);
          }} else if (params[0] instanceof N) {{
            if (params[property] === undefined) value = params[index++]; else value = Reflect.get(params, property, receiver);
          }}
        }} else {{ value = Reflect.get(target, property, receiver); }}
        value = nodeObject(value);
      }}
      return value;
    }},
  }});
}}
const d = ([a, b = "d"]: any): string => typeof a + typeof b;
const i = (q: any): string => typeof q[0];
{use_}
console.log(payload.n); // LOOKUP_N
"#
    )
}

/// `src` with the trap's `@@iterator` test against a variable that holds
/// `Symbol.iterator`: a compare of two non-literals, which rule
/// R-PRIM-EQ-SYM does not decide.
fn iterator_test_undecided(src: &str) -> String {
    let s = src.replace(
        "if (Symbol.iterator === property)",
        "if (ITER === property)",
    );
    assert!(s != src);
    format!("const ITER: any = Symbol.iterator;\n{s}")
}

/// The proof of `src` with and without rule PX-KEY-NUM. Rule R-PRIM-EQ-SYM
/// (ECMA-262 7.2.15 step 1: a String is never strictly equal to a Symbol)
/// keeps every String key out of the trap's `@@iterator` arm, so the
/// literal compare proves the site for "any String" keys too: widening the
/// key (the negative control) claims nothing new, and node passes the trap
/// `@@iterator` and "0" only, the payload staying inside the program. The
/// same holds with the compare undecided: `nodeObject` runs once per call
/// (rule R-GATE-CALLEE), so the value of an unknown key does not reach the
/// results of its other calls, and nothing in the program lets the payload
/// out. The sites above are the negative control of PX-KEY-NUM.
fn tsl_known(src: &str) {
    lookup(src, true, FactsConfig::default()).unwrap();
    lookup(src, true, sabotage()).unwrap();
    let undecided = iterator_test_undecided(src);
    lookup(&undecided, true, FactsConfig::default()).unwrap();
    lookup(&undecided, true, sabotage()).unwrap();
}

/// Destructuring alone: the array pattern's GetIterator and the
/// ArrayIterator's index reads through the trap leave the Proxy inside the
/// program.
#[test]
fn tsl_parameter_proxy_array_pattern_stays_known() {
    tsl_known(&tsl("console.log(d(proxyParams([new N()])));"));
}

/// The same with an index read `q[0]` of the Proxy.
#[test]
fn tsl_parameter_proxy_index_read_stays_known() {
    tsl_known(&tsl(
        "console.log(d(proxyParams([new N()])), i(proxyParams([new N()])));",
    ));
}
