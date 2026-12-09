//! WEAKREF1: `new WeakRef(target)` of the constructor reached as a value
//! (a global read, `globalThis.WeakRef`, an alias: the feather workbench's
//! `window: new WeakRef(w3)`) runs the realm declaration of the
//! constructor (ECMA-262 26.1.1.1: OrdinaryCreateFromConstructor with
//! `%WeakRef.prototype%`, [[WeakRefTarget]] = target), and
//! `WeakRef.prototype.deref` gives that slot's value or `undefined`
//! (26.1.3.2, a collected target). `super(t)` of a subclass keeps the
//! target on the instance under construction. The cleanup callback of a
//! FinalizationRegistry made through the value runs as a host job: its
//! throw is not at the construct (26.2.1.1, 9.13). No unknown constructor,
//! no STOP block.

use super::*;
use crate::{Access, SiteFacts};

fn reads<'p>(pf: &'p ProgramFacts, key: &str) -> Vec<&'p SiteFacts> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && !s.is_call && matches!(s.access, Access::Read))
        .collect()
}

fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// Every read of `key`: exact, its receivers `:<class>` objects and at
/// least one of them; `undefined` among them exactly when `undef`.
fn exact_reads(src: &str, key: &str, class: &str, undef: bool) {
    let b = stop_blocks(src);
    assert!(b.is_empty(), "STOP blocks:\n{}", b.join("\n"));
    let pf = facts(src);
    let rs = reads(&pf, key);
    assert!(!rs.is_empty(), "no read of {key}\n{}", pf.dump_text());
    let tail = format!(":{class}");
    for s in rs {
        let has_undef = s
            .receivers
            .iter()
            .any(|r| r.starts_with("primitive:undefined"));
        assert!(
            !s.top
                && s.receivers.iter().any(|r| r.ends_with(&tail))
                && s.receivers
                    .iter()
                    .all(|r| r.ends_with(&tail) || r.starts_with("primitive:undefined"))
                && has_undef == undef,
            "{key}: {:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

/// The workbench shape: the constructor read from the global object, its
/// WeakRef held in a record field, `deref()` called through the field.
#[test]
fn weakref1_value_construct_deref_reaches_the_target() {
    exact_reads(
        r#"
        class Win { v: number; constructor() { this.v = 1; } }
        const WR: any = (globalThis as any).WeakRef;
        function chain(w: any): any[] { return [{ window: new WR(w) }]; }
        const c: any[] = chain(new Win());
        const w: any = c[0].window.deref();
        console.log(w.v);
    "#,
        "v",
        "Win",
        true,
    );
}

/// `WeakRef.prototype.deref.call(r)`: the declared method on a receiver
/// the value construct made.
#[test]
fn weakref1_prototype_deref_call() {
    exact_reads(
        r#"
        class Win { v: number; constructor() { this.v = 1; } }
        const WR: any = (globalThis as any).WeakRef;
        const r: any = new WR(new Win());
        const w: any = WR.prototype.deref.call(r);
        console.log(w.v);
    "#,
        "v",
        "Win",
        true,
    );
}

/// A by-name `new WeakRef(o)` read back through an array (no name fold):
/// the same slot the declaration of `deref` reads.
#[test]
fn weakref1_by_name_construct_deref_through_array() {
    exact_reads(
        r#"
        class Win { v: number; constructor() { this.v = 1; } }
        const rs: any[] = [new WeakRef(new Win())];
        const w: any = rs[0].deref();
        console.log(w.v);
    "#,
        "v",
        "Win",
        true,
    );
}

/// `class X extends WeakRef`: `super(t)` keeps `t` on the instance, whose
/// chain has the subclass's methods and `deref`.
#[test]
fn weakref1_subclass_super_keeps_the_target() {
    let src = r#"
        class Win { v: number; constructor() { this.v = 1; } }
        class Ref extends WeakRef<any> {
            k: number;
            constructor(t: any) { super(t); this.k = 2; }
            get(): any { return this.deref(); }
        }
        const r: any = new Ref(new Win());
        console.log(r.k);
        const w: any = r.get();
        console.log(w.v);
    "#;
    exact_reads(src, "v", "Win", true);
    exact_reads(src, "k", "Ref", false);
}

/// A primitive target: the construct throws a TypeError (CanBeHeldWeakly,
/// 26.1.1.1 step 2); no object reaches `deref`, nothing is unknown.
#[test]
fn weakref1_primitive_target_reaches_no_object() {
    let src = r#"
        const WR: any = (globalThis as any).WeakRef;
        try {
            const r: any = new WR(1);
            const w: any = r.deref();
            console.log(w.v);
        } catch (e: any) {}
    "#;
    let b = stop_blocks(src);
    assert!(b.is_empty(), "STOP blocks:\n{}", b.join("\n"));
    let pf = facts(src);
    for s in reads(&pf, "v") {
        assert!(
            !s.top && s.receivers.iter().all(|r| r.starts_with("primitive:")),
            "{:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

/// The cleanup callback of a registry made through the constructor value
/// runs as a host job: its throw does not reach the `catch` around the
/// construct.
#[test]
fn weakref1_value_finreg_callback_throw_is_the_hosts() {
    let src = r#"
        class Boom { z: number; constructor() { this.z = 3; } }
        const FR: any = (globalThis as any).FinalizationRegistry;
        try {
            const fr: any = new FR(() => { throw new Boom(); });
            const regs: any[] = [fr];
            regs[0].register({}, 1);
        } catch (e: any) {
            console.log(e.z);
        }
    "#;
    let b = stop_blocks(src);
    assert!(b.is_empty(), "STOP blocks:\n{}", b.join("\n"));
    let pf = facts(src);
    for s in reads(&pf, "z") {
        assert!(
            !s.top && !s.receivers.iter().any(|r| r.ends_with(":Boom")),
            "{:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}
