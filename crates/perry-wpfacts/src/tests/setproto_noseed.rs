//! SETPROTO-NOSEED: a prototype change is OrdinarySetPrototypeOf (ECMA-262
//! 10.1.2): it sets [[Prototype]] and writes no own property. The object is
//! HARD (E6) all the same, but no field of it is written by unknown code:
//! a named read of an own key the program wrote reads what it wrote
//! (pino.js: `Object.assign(instance, {..}); Object.setPrototypeOf(instance,
//! proto())`, then `instance.levelVal`). `PERRY_FACTS_E6NOSEED=0`: off.
use super::*;

fn v(src: &str) -> crate::derive::KindFact {
    let pf = facts_with(src, interp_cfg());
    field(tmpl(&pf, "R"), "v").kind.clone()
}

const R: &str = "class R { v: any; constructor(v: any) { this.v = v; } }\n";

#[test]
fn a_prototype_change_writes_no_own_field() {
    for (name, set) in [
        ("object", "Object.setPrototypeOf(o, p);"),
        ("reflect", "Reflect.setPrototypeOf(o, p);"),
        ("dunder", "o.__proto__ = p;"),
    ] {
        let src = format!("{R}function mk(): any {{ return {{ hi() {{ return 1; }} }}; }}\nconst o: any = {{}};\nObject.assign(o, {{ levelVal: 30 }});\nconst p: any = mk();\n{set}\nconst r = new R(o.levelVal);\nconsole.log(r.v, o.hi());\n");
        let k = v(&src);
        eprintln!("{name} {k:?}");
        assert!(
            !k.top
                && k.funcs == 0
                && k.builtin_objs == 0
                && k.prims & crate::model::prim::STR == 0,
            "{name} {k:?}"
        );
    }
}
