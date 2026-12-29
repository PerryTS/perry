//! OWN2 (`gen/own_store.rs`): a computed read `o[k]` after the store
//! `o[k] = v` of the same bindings, in a body where nothing but those keyed
//! accesses touches `o`, reads `o`'s own properties only: never the
//! prototype chain's `Object.prototype` members, so the value stored through
//! it never lands on a built-in (three.js `cloneUniforms`).

use super::*;

fn calls(pf: &ProgramFacts, key: &str) -> Vec<Verdict> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && s.is_call)
        .map(|s| s.verdict.clone())
        .collect()
}

fn proven(pf: &ProgramFacts, key: &str) -> bool {
    let v = calls(pf, key);
    !v.is_empty() && v.iter().all(|v| !matches!(v, Verdict::No(_)))
}

fn unproven(pf: &ProgramFacts, key: &str) -> bool {
    let v = calls(pf, key);
    !v.is_empty() && v.iter().any(|v| matches!(v, Verdict::No(_)))
}

/// `cloneUniforms` reduced: `body` is the outer loop body over `u`, `pre`
/// runs before the program. The uniforms come from a parameter, so the keys
/// are any string (`constructor` included); `size()` is called only on the
/// `V` stored through `dst[u]`.
fn clone(pre: &str, body: &str) -> ProgramFacts {
    facts(&format!(
        r#"
        "use strict";
        {pre}
        class V {{ n = 1; size(): number {{ return this.n; }} }}
        function clone(src: any): any {{
            const dst: any = {{}};
            for (const u in src) {{
                {body}
            }}
            return dst;
        }}
        function make(names: string[]): any {{
            const o: any = {{}};
            for (const n of names) o[n] = {{ p: 1 }};
            return o;
        }}
        const out = clone(make(["a", "constructor", "toString"]));
        console.log(out.a.p[0].size());
        "#
    ))
}

const STORE: &str = "dst[u] = {};";
const INNER: &str = r#"for (const p in src[u]) { const arr = [new V()]; const entry = dst[u]; entry.chainMark; entry[p] = arr; }"#;

/// DEC 250 leaves Object.prototype.constructor writable. Give an ordinary
/// lookup a program object to find under that key. The chainMark receiver
/// is the same entry used for the indexed store in the loop.
fn with_constructor(pre: &str, body: &str, reads_chain: bool) -> ProgramFacts {
    let pf = clone(
        &format!(
            "class Inherited {{ chainMark = 0; }} Object.prototype.constructor = new Inherited(); {pre}"
        ),
        body,
    );
    let entry = site(&pf, "chainMark");
    assert!(!entry.top, "{:?}", entry.receivers);
    assert_eq!(
        entry.receivers.iter().any(|r| r == "t.ts:Inherited"),
        reads_chain,
        "{:?}",
        entry.receivers
    );
    pf
}

#[test]
fn read_after_store_reads_own_only() {
    let pf = with_constructor("", &format!("{STORE} {INNER}"), false);
    assert!(proven(&pf, "size"), "{:?}", calls(&pf, "size"));
}

// ---- controls: the read stays ordinary ----

#[test]
fn delete_between_keeps_chain() {
    let pf = with_constructor("", &format!("{STORE} delete dst[u]; {INNER}"), true);
    assert!(unproven(&pf, "size"), "{:?}", calls(&pf, "size"));
}

#[test]
fn method_call_on_object_keeps_chain() {
    let pf = with_constructor(
        "",
        &format!("{STORE} if (u === \"z\") dst[u](); {INNER}"),
        true,
    );
    assert!(unproven(&pf, "size"), "{:?}", calls(&pf, "size"));
}

#[test]
fn other_key_binding_keeps_chain() {
    let pf = with_constructor(
        "",
        &format!(
            "const w = u + \"x\"; {STORE} for (const p in src[u]) {{ dst[w][p] = [new V()]; const entry = dst[u]; entry.chainMark; entry[p] = 1; }}"
        ),
        true,
    );
    assert!(unproven(&pf, "size"), "{:?}", calls(&pf, "size"));
}

#[test]
fn read_before_store_keeps_chain() {
    let pf = with_constructor("", &format!("{INNER} {STORE}"), true);
    assert!(unproven(&pf, "size"), "{:?}", calls(&pf, "size"));
}

#[test]
fn conditional_store_keeps_chain() {
    let pf = with_constructor("", &format!("if (u !== \"q\") {{ {STORE} }} {INNER}"), true);
    assert!(unproven(&pf, "size"), "{:?}", calls(&pf, "size"));
}

#[test]
fn object_passed_keeps_chain() {
    let pf = with_constructor(
        "function leak(o: any): void {}",
        &format!("{STORE} leak(dst); {INNER}"),
        true,
    );
    assert!(unproven(&pf, "size"), "{:?}", calls(&pf, "size"));
}

#[test]
fn closure_capture_keeps_chain() {
    let pf = with_constructor(
        "",
        &format!("{STORE} const g = () => dst; g(); {INNER}"),
        true,
    );
    assert!(unproven(&pf, "size"), "{:?}", calls(&pf, "size"));
}

/// The accessor of `Object.prototype` runs in the store's and the read's
/// own walks: what its getter returns is among the read's values.
#[test]
fn prototype_accessor_keeps_chain() {
    let pf = clone(
        r#"class Inherited { chainMark = 0; }
        Object.defineProperty(Object.prototype, "constructor", {
            set(v: any) { }, get() { return new Inherited(); }, configurable: true });"#,
        &format!("{STORE} {INNER}"),
    );
    inherited_read(&pf);
}

fn inherited_read(pf: &ProgramFacts) {
    let entry = site(pf, "chainMark");
    assert!(
        entry.top || entry.receivers.iter().any(|r| r == "t.ts:Inherited"),
        "{:?}",
        entry.receivers
    );
}

#[test]
fn class_getter_off_chain_reads_own_only() {
    // Same rule, a getter on a program prototype: not reachable from a
    // literal's chain, so the read stays own (a control the other way).
    let pf = clone(
        r#"class Q { get zz(): number { return 1; } } new Q().zz;"#,
        &format!("{STORE} {INNER}"),
    );
    assert!(proven(&pf, "size"), "{:?}", calls(&pf, "size"));
}

#[test]
fn annexb_prototype_setter_keeps_chain() {
    // `Object.prototype.__defineSetter__` under a key the for-in yields:
    // the store runs the setter with `this` = dst, which defines the key.
    let pf = clone(
        r#"class Inherited { chainMark = 0; }
        (Object.prototype as any).__defineSetter__("constructor", function (this: any, v: any) {
            Object.defineProperty(this, "constructor", { value: new Inherited() }); });"#,
        &format!("{STORE} {INNER}"),
    );
    inherited_read(&pf);
}
