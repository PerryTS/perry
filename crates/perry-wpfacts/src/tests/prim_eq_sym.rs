//! Rule R-PRIM-EQ-SYM: `x === Symbol.<wellKnown>` / `x !== Symbol.<wellKnown>`
//! (either order) is decided by the values `x` can hold (IsStrictlyEqual,
//! ECMA-262 7.2.15; SameValueNonNumber, 7.2.12; `!==` 13.11.1). A value of
//! another type is never equal; a Symbol is equal exactly when it is the
//! same Symbol value, and each well-known Symbol is one value (6.1.5.1).
//! As in `prim_eq`, an arm whose test never gets `true` runs nothing in the
//! solve, and each `never` has a twin in which the arm runs.
use super::prim_eq::{hit_of, never, runs, src};
use super::*;

/// `f(arg)` whose `then` arm stores into `holder.hit` under `test` on `k`.
fn then_arm(test: &str, arg: &str) -> String {
    format!("function f(k: any) {{ if ({test}) {{ holder.hit = {{ h: 1 }}; }} }}\nf({arg});\n")
}

/// `f(arg)` whose `else` arm stores into `holder.hit` under `test` on `k`.
fn else_arm(test: &str, arg: &str) -> String {
    format!(
        "function f(k: any) {{ if ({test}) {{ holder.a = {{ a: 1 }}; }} else {{ holder.hit = {{ h: 1 }}; }} }}\nf({arg});\n"
    )
}

const EQ: &str = "k === Symbol.iterator";
const NE: &str = "k !== Symbol.iterator";

#[test]
fn the_same_well_known_symbol_is_equal_and_only_equal() {
    runs(&then_arm(EQ, "Symbol.iterator"));
    never(&else_arm(EQ, "Symbol.iterator"));
    runs(&then_arm("k === Symbol.toPrimitive", "Symbol.toPrimitive"));
    never(&else_arm("k === Symbol.toPrimitive", "Symbol.toPrimitive"));
}

#[test]
fn a_symbol_of_another_identity_is_never_equal() {
    for other in [
        "Symbol.asyncIterator",
        "Symbol.toStringTag",
        "Symbol.for(\"iterator\")",
        "Symbol(\"Symbol.iterator\")",
        "Symbol()",
    ] {
        never(&then_arm(EQ, other));
        runs(&else_arm(EQ, other));
    }
}

#[test]
fn a_value_of_another_type_is_never_equal() {
    for other in [
        "\"Symbol.iterator\"",
        "\"@@iterator\"",
        "1",
        "10n",
        "true",
        "null",
        "undefined",
        "{}",
        "[]",
        "() => 1",
        "process.argv[2]",
    ] {
        never(&then_arm(EQ, other));
        runs(&else_arm(EQ, other));
    }
}

#[test]
fn a_symbol_of_unknown_identity_gives_both() {
    let own = "(Object.getOwnPropertySymbols({ [Symbol.iterator]: 1 }) as any)[0]";
    runs(&then_arm(EQ, own));
    runs(&else_arm(EQ, own));
}

#[test]
fn an_unknown_value_gives_both() {
    let unknown = "(globalThis as any)[process.argv[2]]()";
    runs(&then_arm(EQ, unknown));
    runs(&else_arm(EQ, unknown));
}

#[test]
fn not_equal_is_the_negation() {
    never(&then_arm(NE, "Symbol.iterator"));
    runs(&else_arm(NE, "Symbol.iterator"));
    for other in ["Symbol.asyncIterator", "\"x\"", "{}", "undefined"] {
        runs(&then_arm(NE, other));
        never(&else_arm(NE, other));
    }
}

#[test]
fn the_literal_may_stand_on_the_left() {
    runs(&then_arm("Symbol.iterator === k", "Symbol.iterator"));
    never(&else_arm("Symbol.iterator === k", "Symbol.iterator"));
    never(&then_arm("Symbol.iterator === k", "\"x\""));
    never(&then_arm("Symbol.iterator !== k", "Symbol.iterator"));
    never(&else_arm("Symbol.iterator !== k", "Symbol.asyncIterator"));
}

#[test]
fn a_later_value_opens_the_arm() {
    let head = then_arm(EQ, "\"x\"");
    never(&head);
    never(&format!("{head}f(Symbol.asyncIterator);"));
    runs(&format!(
        "{head}f(Symbol.asyncIterator); f(Symbol.iterator);"
    ));
    // The `else` arm of a compare that was only ever equal.
    let head = else_arm(EQ, "Symbol.iterator");
    never(&head);
    runs(&format!("{head}f(Symbol.hasInstance);"));
}

#[test]
fn a_symbol_read_off_a_field_keeps_its_identity() {
    let head = |arg: &str| {
        format!(
            "class A {{ key: any; constructor(k: any) {{ this.key = k; }} }}\nfunction f(a: any) {{ if (a.key === Symbol.iterator) {{ holder.hit = {{ h: 1 }}; }} }}\nf(new A({arg}));\n"
        )
    };
    never(&head("Symbol.asyncIterator"));
    never(&head("\"iterator\""));
    runs(&head("Symbol.iterator"));
}

/// A get trap that tests its key against `Symbol.iterator`: a named read
/// and a read by any String run the trap with a String key (10.5.8 step 8),
/// which is never a Symbol, so the iterator arm stays shut until the Proxy
/// is iterated (GetIterator, 7.4.3, reads `@@iterator` through the trap).
#[test]
fn a_string_key_never_opens_the_iterator_arm_of_a_get_trap() {
    let head = |op: &str| {
        format!(
            "const px: any = new Proxy({{ foo: 1 }}, {{ get(t: any, k: any, r: any) {{ if (Symbol.iterator === k) {{ holder.hit = {{ h: 1 }}; return undefined; }} return Reflect.get(t, k, r); }} }});\n{op}\n"
        )
    };
    never(&head("console.log(px.foo);"));
    // `process.argv[2]` is a String or `undefined`; the key of `undefined`,
    // `null`, a Boolean or a BigInt is its ToString (7.1.19), a String.
    never(&head("console.log(px.foo, px[process.argv[2]]);"));
    never(&head(
        "const u: any = Math.random() < 0.5 ? null : Math.random() < 0.5 ? true : 1n; console.log(px.foo, px[u]);",
    ));
    // An object key is what its ToPrimitive returns: any Symbol too.
    runs(&head(
        "const o: any = { [Symbol.toPrimitive]() { return Symbol.iterator; } }; console.log(px.foo, px[o]);",
    ));
    runs(&head("console.log(px.foo, px[Symbol.iterator]);"));
    runs(&head(
        "try { for (const x of px) { console.log(x); } } catch (e) { }",
    ));
}

/// The getProxyParameters shape of three.js (TSL `Fn(([a, b]) => ...)`): the
/// get trap answers `@@iterator` with its own iterator and every other key
/// positionally. Without the rule the String-key instances of the trap ran
/// the iterator arm too and the array pattern's elements were unknown; with
/// it every read and call site of the program is proven.
const PARAMS_PROXY: &str = r#"
class N { tag(): string { return "N"; } }
function getValueType(v: any): any { if (v === undefined || v === null) return null; const t = typeof v; if (v instanceof N) return "node"; if (t === "function") return "shader"; if (t === "number") return "float"; return t; }
const ShaderNodeObject = function (obj: any, altType: any = null): any { const type = getValueType(obj); if (type === "node") return obj; else if (type === "float") return nodeObject(new N()); else if (type === "shader") return obj; return obj; };
const nodeObject = (val: any, altType: any = null): any => ShaderNodeObject(val, altType);
function proxyParams(params: any[]): any {
  let index = 0;
  return new Proxy(params, {
    get: (target: any, property: any, receiver: any): any => {
      let value: any;
      if (property === "length") { value = params.length; return value; }
      if (Symbol.iterator === property) {
        value = function () { let i = 0; return { next: (): any => i < params.length ? { value: nodeObject(params[i++]), done: false } : { value: undefined, done: true } }; };
      } else {
        if (params.length > 0) {
          if (Object.getPrototypeOf(params[0]) === Object.prototype) {
            const objectTarget = params[0];
            if (objectTarget[property] === undefined) value = objectTarget[index++]; else value = Reflect.get(objectTarget, property, receiver);
          } else if (params[0] instanceof N) {
            if (params[property] === undefined) value = params[index++]; else value = Reflect.get(params, property, receiver);
          }
        } else { value = Reflect.get(target, property, receiver); }
        value = nodeObject(value);
      }
      return value;
    },
  });
}
const d = ([a, b = "d"]: any): string => typeof a + typeof b;
console.log(d(proxyParams([new N()])));
"#;

#[test]
fn the_parameters_proxy_shape_is_proven() {
    let pf = facts(PARAMS_PROXY);
    let no: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| matches!(s.verdict, Verdict::No(_)))
        .map(|s| (&s.key, s.byte_offset, &s.verdict))
        .collect();
    assert!(
        !pf.sites.is_empty() && no.is_empty(),
        "unproven sites: {no:?}\n{}",
        pf.dump_text()
    );
}

/// Negative control: `PERRY_FACTS_SABOTAGE=primeqsym` never finds a Symbol
/// equal to a well-known Symbol literal, so an arm that runs is declared
/// dead (a verify-facts build stops there). The String control `primeq`
/// leaves a Symbol literal alone.
#[test]
fn sabotage_closes_an_arm_that_runs() {
    let s = src(&format!("{}f(\"x\");", then_arm(EQ, "Symbol.iterator")));
    let (top, n) = hit_of(&facts(&s));
    assert!(top || n > 0, "the arm runs without the sabotage");
    let with = |name: &str| {
        hit_of(&facts_with(
            &s,
            FactsConfig {
                sabotage: Some(name.into()),
                ..Default::default()
            },
        ))
    };
    assert_eq!(
        with("primeqsym"),
        (false, 0),
        "the sabotage declares the arm dead"
    );
    let (top, n) = with("primeq");
    assert!(top || n > 0, "the String control leaves the Symbol arm");
}
