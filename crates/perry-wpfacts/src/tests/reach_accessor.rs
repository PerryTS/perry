//! An imported getter runs on reads that let its result escape.

use super::*;

fn hirs(mods: &[(&str, &str)]) -> Vec<(String, perry_hir::Module)> {
    mods.iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir =
                super::foreign_bare(perry_hir::lower_module(&module, name, &path).expect("lowers"));
            for imp in &mut hir.imports {
                if let Some(n) = imp.source.strip_prefix("./") {
                    imp.resolved_path = Some(format!("{n}.ts"));
                }
            }
            (path, hir)
        })
        .collect()
}

fn proven(pf: &ProgramFacts, key: &str) -> bool {
    let s: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert!(!s.is_empty(), "no site .{key}");
    s.iter()
        .all(|s| matches!(s.verdict, Verdict::T0Mono | Verdict::T0Set))
}

/// Module m's classes: `Leaky::get2` leaks its receiver.
const CLASSES: &str = r#"
function leak(o: any): void { (globalThis as any).g = o; }
class Leaky {
  k = 5;
  lm = 7;
  get2(): number { leak(this); return this.k; }
}
class Plain {
  k = 5;
  lm = 7;
}
"#;

/// Module a: `escDeep` lets what its parameter reaches under `host`
/// escape; `bindDeep` calls a method on it (the call escapes its receiver).
const A: &str = r#"
export function escDeep(s: any): void { (globalThis as any).e = s.host; }
export function bindDeep(s: any): any { const host = s.host; return host.get2.bind(host); }
"#;

/// The leaks store into globals an unseen module can read.
fn leaves(m: &str, key: &str) {
    let m = &unseen(m);
    let u = run(m);
    assert!(
        !proven(&u, key),
        ".{key} must remain unproven\n{}",
        u.dump_text()
    );
}

// Node (a.ts + m.ts): prints `9`; `globalThis.e` is pl.
#[test]
fn a_getter_on_a_path_the_callee_lets_escape_leaves() {
    leaves(
        r#"
import { escDeep } from "./a";
const pl = new Plain();
class Getter { get host(): Plain { return pl; } }
escDeep(new Getter());
pl.lm = 9;
console.log(pl.lm);
"#,
        "lm",
    );
}

// Node: prints `5 7`; `globalThis.g` is lk. UEV10's negative (d): the
// receiver of the escaping call is what the getter returns.
#[test]
fn a_getter_on_the_path_runs_in_the_readers_model() {
    leaves(
        r#"
import { bindDeep } from "./a";
const lk = new Leaky();
class Getter { get host(): Leaky { return lk; } }
const g = bindDeep(new Getter());
console.log(g(), lk.lm);
"#,
        "lm",
    );
}

// Node: prints `7`; `globalThis.z` is pl. Getter's unit is not the reading
// statement's.
#[test]
fn a_getter_read_by_another_unit_leaves_with_what_it_returns() {
    leaves(
        r#"
const pl = new Plain();
class Getter { get host(): Plain { return pl; } }
const v: any = new Getter().host;
(globalThis as any).z = v;
console.log(pl.lm);
"#,
        "lm",
    );
}

// Node: prints `7`. An own accessor of a literal on the path (it was
// already left beyond any contract): a control beside the class getters.
#[test]
fn an_own_getter_on_the_path_leaves() {
    leaves(
        r#"
import { escDeep } from "./a";
const pl = new Plain();
escDeep({ get host() { return pl; } });
console.log(pl.lm);
"#,
        "lm",
    );
}

#[test]
fn a_getter_read_by_another_unit_holds_what_it_returns() {
    let m = r#"
const pl = new Plain();
class Getter { get host(): Plain { return pl; } }
class Box { f: any = 0; }
const b = new Box();
b.f = new Getter().host;
console.log(b.f.lm);
"#;
    let w = run(m);
    let wk = &field(tmpl(&w, "Box"), "f").kind;
    assert!(wk.objs.iter().any(|d| d == "m.ts:Plain"), "whole {wk:?}");
}

fn run(m: &str) -> ProgramFacts {
    let mods = [("a", A), ("m", &format!("{CLASSES}{m}")[..])];
    let hirs = hirs(&mods);
    let list: Vec<(String, &perry_hir::Module)> =
        hirs.iter().map(|(p, h)| (p.clone(), h)).collect();
    crate::compute(&list, &FactsConfig::default())
}
