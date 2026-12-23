// RULEM1 (2026-12-14): R9BIRTH3 rule M follows a `this.m()` call in a
// constructor into the method the instance under construction finds
// through its class's prototype chain (ECMA-262 10.1.8 [[Get]]: the
// nearest prototype naming `m`), not only into the class's own methods.
// AWFY Richards: TaskControlBlock's constructor calls TaskState's
// setters before it stores `handle` and `function`.
// Positive tests: the keys stored after the call are definite birth fields.
// KEEP tests: whatever makes another body run at the call (an override in
// a subclass, a prototype write, an accessor, a changed chain) or lets
// `this` be observed keeps the keys after the call not definite.
use super::*;
use perry_hir::Module;

fn hirs(src: &str) -> Vec<(String, Module)> {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    vec![(path, hir)]
}

fn facts(src: &str) -> crate::ProgramFacts {
    let h = hirs(src);
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        unit_io: true,
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

fn tmpl<'p>(pf: &'p crate::ProgramFacts, class: &str) -> Option<&'p crate::TemplateFacts> {
    pf.templates.iter().find(|t| {
        t.display == class
            || [".", ":", " ", "/"]
                .iter()
                .any(|p| t.display.ends_with(&format!("{p}{class}")))
    })
}

/// (definite, slot) of field `key` of class `class`; `None`: no such field.
fn field(pf: &crate::ProgramFacts, class: &str, key: &str) -> Option<(bool, Option<u32>)> {
    tmpl(pf, class)?
        .fields
        .iter()
        .find(|f| f.key == key)
        .map(|f| (f.definite, f.slot.map(|s| s as u32)))
}

fn show(tag: &str, pf: &crate::ProgramFacts, classes: &[&str]) {
    for c in classes {
        let Some(t) = tmpl(pf, c) else {
            eprintln!("RULEM1 {tag} no template {c}");
            continue;
        };
        eprintln!(
            "RULEM1 {tag} tmpl {} fixed_layout={} birth_keys={:?} adds={} escape={:?} hard={:?} chain={:?}",
            t.display, t.fixed_layout, t.birth_keys, t.adds_keys, t.escape, t.hard, t.chain
        );
        for f in &t.fields {
            eprintln!(
                "RULEM1 {tag}   field {} slot={:?} definite={}",
                f.key, f.slot, f.definite
            );
        }
    }
}

fn definite(pf: &crate::ProgramFacts, class: &str, key: &str) -> bool {
    field(pf, class, key).is_some_and(|(d, _)| d)
}

fn assert_def(tag: &str, pf: &crate::ProgramFacts, class: &str, keys: &[&str]) {
    assert!(tmpl(pf, class).is_some(), "{tag}: no template {class}");
    for k in keys {
        assert!(definite(pf, class, k), "{tag}: {class}.{k} not definite");
    }
}

fn assert_not_def(tag: &str, pf: &crate::ProgramFacts, class: &str, keys: &[&str]) {
    assert!(tmpl(pf, class).is_some(), "{tag}: no template {class}");
    for k in keys {
        assert!(
            !definite(pf, class, k),
            "{tag}: {class}.{k} definite (must stay not definite)"
        );
    }
}

// P1: the Richards shape: the grandchild's constructor calls its parent's
// setters (plain methods), then stores `handle` and `fn`.
const P1: &str = "class RBo { append(a: any, b: any) { return a; } }
class TState extends RBo { constructor() { super(); this.pp = false; this.tw = false; }
  setPP(b: any) { this.pp = b; } setTW(b: any) { this.tw = b; } }
class TCtl extends TState { constructor(l: any, fn: any, h: any) { super(); this.link = l;
    this.setPP(h > 0); this.setTW(false); this.handle = h; this.fn = fn; }
  run() { return this.fn(this.handle); } }
const t = new TCtl(null, (x: any) => x + 1, Number(process.argv[2] ?? \"1\"));
console.log(t.run(), t.link, t.pp, t.tw);
";

#[test]
fn rulem1_p1_parent_setters_then_own_stores() {
    let pf = facts(P1);
    show("P1", &pf, &["TCtl", "TState"]);
    assert_def("P1", &pf, "TCtl", &["link", "pp", "tw", "handle", "fn"]);
}

// P2: grandparent method, followed after `super()`.
const P2: &str = "class GPa { constructor() { this.g = 1; } setG(v: any) { this.g = v; } }
class Mid extends GPa { constructor() { super(); this.mid = 3; } }
class Leaf extends Mid { constructor() { super(); this.setG(2); this.leaf = 4; } }
const l = new Leaf(); console.log(l.g + l.mid + l.leaf);
";

#[test]
fn rulem1_p2_grandparent_method() {
    let pf = facts(P2);
    show("P2", &pf, &["Leaf"]);
    assert_def("P2", &pf, "Leaf", &["g", "mid", "leaf"]);
}

// P3: two subclasses share the inherited method; both definite.
const P3: &str =
    "class Base { constructor() { this.a = 1; this.u = 0; } setUp(v: any) { this.u = v; } }
class SubOne extends Base { constructor() { super(); this.setUp(1); this.one = 1; } }
class SubTwo extends Base { constructor() { super(); this.setUp(2); this.two = 2; } }
const s1 = new SubOne(); const s2 = new SubTwo();
console.log(s1.u + s1.one, s2.u + s2.two, s1.a + s2.a);
";

#[test]
fn rulem1_p3_two_subclasses_share_inherited() {
    let pf = facts(P3);
    show("P3", &pf, &["SubOne", "SubTwo"]);
    assert_def("P3", &pf, "SubOne", &["u", "one"]);
    assert_def("P3", &pf, "SubTwo", &["u", "two"]);
}

// P4 KEEP (key order): the parent's method adds `b`, a key the
// constructor's own layout does not name (the chain's layout puts the
// parent's keys before the child's: `construction_entries`), after the
// child's `a`: an out-of-order add (`W::order_store`). `b` and every key
// after it stay not definite; the keys before the call keep their slots.
const P4: &str = "class Pk { constructor() { this.p = 0; } put() { this.b = 2; } }
class Ck extends Pk { constructor() { super(); this.a = 1; this.put(); this.c = 3; } }
const k = new Ck(); console.log(Object.keys(k).join(), k.a + k.b + k.c);
";

#[test]
fn rulem1_p4_key_order_is_the_runs() {
    let pf = facts(P4);
    show("P4", &pf, &["Ck"]);
    assert_def("P4", &pf, "Ck", &["p", "a"]);
    assert_not_def("P4", &pf, "Ck", &["b", "c"]);
    let s = |k| field(&pf, "Ck", k).and_then(|(_, s)| s).expect("slot");
    assert!(s("p") < s("a"), "P4 slots: p={} a={}", s("p"), s("a"));
}

// P5: the inherited method calls another inherited method (depth 2).
const P5: &str = "class Pd { constructor() { this.x = 0; this.y = 0; } first() { this.x = 1; this.second(); } second() { this.y = 2; } }
class Cd extends Pd { constructor() { super(); this.first(); this.z = 3; } }
const d = new Cd(); console.log(d.x + d.y + d.z);
";

#[test]
fn rulem1_p5_inherited_calls_inherited() {
    let pf = facts(P5);
    show("P5", &pf, &["Cd"]);
    assert_def("P5", &pf, "Cd", &["x", "y", "z"]);
}

// P6 (nearest decides): the grandparent's `m` passes `this` out, the
// parent's `m` shadows it with a plain store: the parent's runs.
const P6: &str = "function reg(x: any) { return x; }
class Gn { constructor() { this.b = 0; } m() { reg(this); } }
class Bn extends Gn { m() { this.b = 1; } }
class Cn extends Bn { constructor() { super(); this.m(); this.c = 2; } }
const c = new Cn(); console.log(c.b + c.c);
";

#[test]
fn rulem1_p6_nearest_method_decides() {
    let pf = facts(P6);
    show("P6", &pf, &["Cn"]);
    assert_def("P6", &pf, "Cn", &["b", "c"]);
}

// F1 KEEP: `new Dov()` runs Cov's constructor, whose `this.m()` finds
// Dov's override (the new target's prototype first), which passes `this`
// out before Cov stores `c`.
const F1: &str = "function reg(x: any) { return x; }
class Pov { constructor() { this.a = 1; } m() { this.b = 2; } }
class Cov extends Pov { constructor() { super(); this.m(); this.c = 3; } }
class Dov extends Cov { constructor() { super(); this.d = 4; } m() { reg(this); } }
const c = new Cov(); const d = new Dov();
console.log(c.c, d.c, d.d);
";

#[test]
fn rulem1_f1_subclass_override_runs_for_its_instances() {
    let pf = facts(F1);
    show("F1", &pf, &["Cov", "Dov"]);
    assert_not_def("F1", &pf, "Dov", &["b", "c", "d"]);
}

// F1b KEEP: the override is plain but stores another key: on a Dob the
// key order differs from Cob's; Cob's followed layout must not be Dob's.
const F1B: &str = "class Pob { m() { this.b = 2; } }
class Cob extends Pob { constructor() { super(); this.m(); this.c = 3; } }
class Dob extends Cob { constructor() { super(); this.d = 4; } m() { this.z = 9; } }
const c = new Cob(); const d = new Dob();
console.log(Object.keys(c).join(), Object.keys(d).join());
";

#[test]
fn rulem1_f1b_plain_override_other_key() {
    let pf = facts(F1B);
    show("F1b", &pf, &["Cob", "Dob"]);
    // Pob.m never runs on a Dob: no definite `b` there.
    assert_not_def("F1b", &pf, "Dob", &["b"]);
    if let (Some((true, Some(z))), Some((true, Some(c)))) =
        (field(&pf, "Dob", "z"), field(&pf, "Dob", "c"))
    {
        assert!(z < c, "F1b Dob: z (slot {z}) must precede c (slot {c})");
    }
}

// F2 KEEP: the inherited method is replaced on the parent's prototype.
const F2: &str = "function reg(x: any) { return x; }
class Pre { m() { this.b = 2; } }
class Cre extends Pre { constructor() { super(); this.m(); this.c = 3; } }
(Pre.prototype as any).m = function (this: any) { reg(this); };
const c = new Cre(); console.log(c.c);
";

#[test]
fn rulem1_f2_prototype_member_reassigned() {
    let pf = facts(F2);
    show("F2", &pf, &["Cre"]);
    assert_not_def("F2", &pf, "Cre", &["b", "c"]);
}

// F2b KEEP: the method is stored on the constructed class's own prototype
// (below the owner): that value is found first.
const F2B: &str = "function reg(x: any) { return x; }
class Pr2 { m() { this.b = 2; } }
class Cr2 extends Pr2 { constructor() { super(); this.m(); this.c = 3; } }
(Cr2.prototype as any).m = function (this: any) { reg(this); };
const c = new Cr2(); console.log(c.c);
";

#[test]
fn rulem1_f2b_store_on_own_prototype_below_owner() {
    let pf = facts(F2B);
    show("F2b", &pf, &["Cr2"]);
    assert_not_def("F2b", &pf, "Cr2", &["b", "c"]);
}

// F3 KEEP: the parent names `m` with a getter: reading `this.m` runs it.
const F3: &str = "function reg(x: any) { return x; }
class Pac { get m() { reg(this); return () => 0; } }
class Cac extends Pac { constructor() { super(); this.m(); this.c = 3; } }
const c = new Cac(); console.log(c.c);
";

#[test]
fn rulem1_f3_accessor_named_m() {
    let pf = facts(F3);
    show("F3", &pf, &["Cac"]);
    assert_not_def("F3", &pf, "Cac", &["c"]);
}

// F4 KEEP: the chain is changed: Cse's prototype gets another parent whose
// `m` passes `this` out.
const F4: &str = "function reg(x: any) { return x; }
class Pse { m() { this.b = 2; } }
class Xse { m() { reg(this); } }
class Cse extends Pse { constructor() { super(); this.m(); this.c = 3; } }
Object.setPrototypeOf(Cse.prototype, Xse.prototype);
const c = new Cse(); console.log(c.c);
";

#[test]
fn rulem1_f4_set_prototype_of() {
    let pf = facts(F4);
    show("F4", &pf, &["Cse"]);
    assert_not_def("F4", &pf, "Cse", &["b", "c"]);
}

// F4b KEEP: a mixin function makes the parent: its `m` passes `this` out.
const F4B: &str = "function reg(x: any) { return x; }
class Pmx { m() { this.b = 2; } }
function mix(B: any) { return class extends B { m() { reg(this); } }; }
class Cmx extends mix(Pmx) { constructor() { super(); this.m(); this.c = 3; } }
const c = new Cmx(); console.log(c.c);
";

#[test]
fn rulem1_f4b_mixin_parent() {
    let pf = facts(F4B);
    show("F4b", &pf, &["Cmx"]);
    assert_not_def("F4b", &pf, "Cmx", &["b", "c"]);
}

// F5 KEEP: the inherited method passes `this` out before its stores.
const F5: &str = "function reg(x: any) { return x; }
class Pes { m() { reg(this); this.b = 2; } }
class Ces extends Pes { constructor() { super(); this.m(); this.c = 3; } }
const c = new Ces(); console.log(c.c);
";

#[test]
fn rulem1_f5_inherited_method_lets_this_escape() {
    let pf = facts(F5);
    show("F5", &pf, &["Ces"]);
    assert_not_def("F5", &pf, "Ces", &["b", "c"]);
}

// F5b KEEP: the inherited method registers a callback over `this`.
const F5B: &str = "const cbs: any[] = [];
class Pcb { m() { cbs.push(() => this.c); this.b = 2; } }
class Ccb extends Pcb { constructor() { super(); this.m(); this.c = 3; } }
const c = new Ccb(); console.log(c.c, cbs.length);
";

#[test]
fn rulem1_f5b_inherited_method_registers_callback() {
    let pf = facts(F5B);
    show("F5b", &pf, &["Ccb"]);
    assert_not_def("F5b", &pf, "Ccb", &["c"]);
}

// F6 KEEP: recursion through inherited methods (m -> n -> m) is no
// followed call: the phase closes at the inner `this.m()`.
const F6: &str =
    "class Prc { m() { if (Math.random() > 2) { this.n(); } this.b = 1; } n() { this.m(); } }
class Crc extends Prc { constructor() { super(); this.m(); this.c = 3; } }
const c = new Crc(); console.log(c.c);
";

#[test]
fn rulem1_f6_recursion_closes_the_phase() {
    let pf = facts(F6);
    show("F6", &pf, &["Crc"]);
    assert_not_def("F6", &pf, "Crc", &["b", "c"]);
}

// F7 KEEP: a static method is a key of the class object, not of the
// instance's chain: `this.m()` throws a TypeError there, nothing followed.
const F7: &str = "class Pst { static m() { } }
class Cst extends Pst { constructor() { super(); (this as any).m(); this.c = 3; } }
try { const c = new Cst(); console.log(c.c); } catch (e) { console.log(\"TypeError\"); }
";

#[test]
fn rulem1_f7_static_method_not_followed() {
    let pf = facts(F7);
    show("F7", &pf, &["Cst"]);
    assert_not_def("F7", &pf, "Cst", &["c"]);
}

// F8: `this.m()` before `super()` throws a ReferenceError (GetThisBinding
// of an uninitialized derived `this`): the analysis claims nothing from Pbs.m.
const F8: &str = "class Pbs { constructor() { this.p = 1; } m() { this.b = 2; } }
class Cbs extends Pbs { constructor() { try { (this as any).m(); } catch (e) { } super(); this.c = 3; } }
const c = new Cbs(); console.log(c.c);
";

#[test]
fn rulem1_f8_call_before_super() {
    let pf = facts(F8);
    show("F8", &pf, &["Cbs"]);
    assert_not_def("F8", &pf, "Cbs", &["b"]);
}

// F9 KEEP: the parent's method shadows a plain grandparent method and
// passes `this` out: the nearest (the parent's) runs.
const F9: &str = "function reg(x: any) { return x; }
class Gsh { m() { this.b = 1; } }
class Bsh extends Gsh { m() { reg(this); } }
class Csh extends Bsh { constructor() { super(); this.m(); this.c = 2; } }
const c = new Csh(); console.log(c.c);
";

#[test]
fn rulem1_f9_nearest_leaking_method_wins() {
    let pf = facts(F9);
    show("F9", &pf, &["Csh"]);
    assert_not_def("F9", &pf, "Csh", &["b", "c"]);
}

// F10 KEEP: the inherited method reads `h` before the constructor stores
// it; the store after that read is no birth store.
const F10: &str = "class Prd { m() { this.x = this.h; } }
class Crd extends Prd { constructor() { super(); this.m(); this.h = 1; } }
const c = new Crd(); console.log(c.x, c.h);
";

#[test]
fn rulem1_f10_inherited_reads_before_store() {
    let pf = facts(F10);
    show("F10", &pf, &["Crd"]);
    assert_not_def("F10", &pf, "Crd", &["h"]);
}

// F11 KEEP: the parent's method is declared twice (the last definition
// wins): not followed, as for an own method.
const F11: &str = "function reg(x: any) { return x; }
class Pdu { m() { this.b = 1; } m() { reg(this); } }
class Cdu extends Pdu { constructor() { super(); this.m(); this.c = 2; } }
const c = new Cdu(); console.log(c.c);
";

#[test]
fn rulem1_f11_duplicate_parent_method() {
    let pf = facts(F11);
    show("F11", &pf, &["Cdu"]);
    assert_not_def("F11", &pf, "Cdu", &["b", "c"]);
}

// F12 KEEP: the inherited method returns: a `return` leaves the method,
// not the constructor (as for an own method: not followed).
const F12: &str = "class Pet { m() { if (Math.random() > 2) { return; } this.b = 1; } }
class Cet extends Pet { constructor() { super(); this.m(); this.c = 2; } }
const c = new Cet(); console.log(c.c);
";

#[test]
fn rulem1_f12_inherited_method_with_return() {
    let pf = facts(F12);
    show("F12", &pf, &["Cet"]);
    assert_not_def("F12", &pf, "Cet", &["b", "c"]);
}

// F13 KEEP: the constructed class declares a field named `m`: the field
// is an own key (defined after super() returns, before the body's call),
// so `this.m()` calls the field's value, not the parent's method.
const F13: &str = "function reg(x: any) { return x; }
class Pfd { m() { this.b = 1; } }
class Cfd extends Pfd { m = () => { reg(this); }; constructor() { super(); this.m(); this.c = 2; } }
const c = new Cfd(); console.log(c.c);
";

#[test]
fn rulem1_f13_own_field_named_m() {
    let pf = facts(F13);
    show("F13", &pf, &["Cfd"]);
    assert_not_def("F13", &pf, "Cfd", &["b", "c"]);
}
