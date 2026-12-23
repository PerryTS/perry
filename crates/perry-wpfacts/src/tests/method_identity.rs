//! `method_identity`: which literal methods the program reads as a value.
use super::facts_with;
use crate::FactsConfig;

const MK: &str =
    "function mk(i: number) { return { id: i, m(mark: number) { return mark + 1; } }; }\n";

/// How many literal methods of `MK` plus `src` are unread.
fn unread(src: &str) -> usize {
    facts_with(&format!("{MK}{src}"), FactsConfig::default())
        .unread_methods
        .len()
}

#[test]
fn a_method_that_is_only_called_is_unread() {
    for src in [
        "console.log(mk(1).m(1));\n",
        "const xs = [mk(1), mk(2)];\nlet s = 0;\nfor (let i = 0; i < xs.length; i++) s += xs[i].m(1);\nconsole.log(s);\n",
        "const xs: any[] = [];\nfor (let i = 0; i < 9; i++) xs.push(mk(i));\nlet s = 0;\nfor (const o of xs) s += o.m(1);\nconsole.log(s);\n",
        "function run(o: { m(mark: number): number }) { return o.m(2); }\nconsole.log(run(mk(1)) + run(mk(2)));\n",
    ] {
        assert_eq!(unread(src), 1, "{src}");
    }
}

#[test]
fn a_method_whose_value_the_program_reads_is_not() {
    for src in [
        "const a = mk(1), b = mk(2);\nconsole.log(a.m === b.m);\n",
        "const a: any = mk(1);\na.m.x = 1;\nconsole.log((mk(2) as any).m.x);\n",
        "const a: any = mk(1);\nconsole.log(a[process.argv[2]]);\n",
        "console.log(Object.values(mk(1)).length);\n",
        "const w = new WeakMap<object, number>();\nw.set(mk(1).m, 1);\nconsole.log(w.has(mk(2).m));\n",
        "const { m } = mk(1);\nconsole.log(m === mk(2).m);\n",
        "console.log(Reflect.get(mk(1), \"m\") === Reflect.get(mk(2), \"m\"));\n",
        "console.log(Object.getOwnPropertyDescriptor(mk(1), \"m\")!.value === mk(2).m);\n",
        "const f = (o: any) => ({ ...o });\nconsole.log(f(mk(1)).m === f(mk(2)).m);\n",
        "function same(a: any, b: any) { return a.m === b.m; }\nconsole.log(same(mk(1), mk(2)));\n",
        "function get(o: any) { return o.m; }\nconst s = new Set([get(mk(1)), get(mk(2))]);\nconsole.log(s.size);\n",
        "function pick(o: any, k: string) { return o[k]; }\nconsole.log(pick(mk(1), \"m\") === pick(mk(2), \"m\"));\n",
        "for (const v of Object.entries(mk(1))) console.log(v[1] === mk(2).m);\n",
        "const a: any = mk(1);\nfor (const k in a) if (a[k] === (mk(2) as any)[k]) console.log(k);\n",
        "const p = new Proxy(mk(1), { get(t: any, k) { return t[k]; } });\nconsole.log(p.m === mk(2).m);\n",
        "class A { h = mk(1); }\nconst { h: { m } } = new A();\nconsole.log(m === mk(2).m);\n",
        "Object.freeze(mk(1).m);\nconsole.log(Object.isFrozen(mk(2).m));\n",
        "console.log(new Function(\"a\", \"b\", \"return a.m === b.m\")(mk(1), mk(2)));\n",
    ] {
        assert_eq!(unread(src), 0, "{src}");
    }
}

#[test]
fn a_generator_method_is_not() {
    let pf = facts_with(
        "function mk() { return { *g(mark: number) { yield mark; } }; }\nconsole.log(mk().g(1).next().value);\n",
        FactsConfig::default(),
    );
    assert!(pf.unread_methods.is_empty());
}
