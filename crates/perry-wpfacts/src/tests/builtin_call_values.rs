//! Values of built-in calls.
use super::value_kinds::kinds;
use super::*;
use perry_hir::ValueKinds as K;

fn ways(f: &str, args: &str) -> [String; 9] {
    [
        format!("{f}({args});"),
        format!("Reflect.apply({f}, null, [{args}]);"),
        format!("{f}.call(null, {args});"),
        format!("{f}.apply(null, [{args}]);"),
        format!("{f}.bind(null)({args});"),
        format!("const list: any = [{args}]; {f}(...(list as [any, any, any]));"),
        format!("const run = (g: any, ...xs: any[]) => g(...xs); run({f}, {args});"),
        format!("const m: any = new Map([[\"k\", {f}]]); m.get(\"k\")({args});"),
        format!("Reflect.apply(Reflect.apply, null, [{f}, null, [{args}]]);"),
    ]
}

fn number_member(f: &str, args: &str, key: &str, want: u16) {
    for way in ways(f, args) {
        let src = format!(
            "export {{}};\n{way}\nconst v: any = (Number as any).{key};\nconsole.log(v);\n"
        );
        let got = kinds(&src, key);
        assert!(got & want == want, "{got:#x} lacks {want:#x}\n{src}");
    }
}

const DESC: &str = "{ value: () => 1, writable: true, configurable: true }";

#[test]
fn prototype_value() {
    for f in ["Object.setPrototypeOf", "Reflect.setPrototypeOf"] {
        number_member(f, "Number, { extra() { return 1; } }", "extra", K::FUNCTION);
    }
}

#[test]
fn defined_value() {
    for f in ["Object.defineProperty", "Reflect.defineProperty"] {
        number_member(
            f,
            &format!("Number, \"extra\", {DESC}"),
            "extra",
            K::FUNCTION,
        );
    }
    let args = format!("Number, {{ extra: {DESC} }}");
    number_member("Object.defineProperties", &args, "extra", K::FUNCTION);
}

#[test]
fn set_value() {
    for args in [
        "Number, \"extra\", () => 1",
        "Number, \"extra\", () => 1, Number",
    ] {
        number_member("Reflect.set", args, "extra", K::FUNCTION);
    }
}

#[test]
fn deleted_value() {
    number_member(
        "Reflect.deleteProperty",
        "Number, \"isInteger\"",
        "isInteger",
        K::UNDEFINED,
    );
}

#[test]
fn list_values() {
    let d = DESC;
    let lists = [
        format!("const list: any[] = []; list.push(Number, \"extra\", {d});"),
        format!("const list: any[] = []; for (const x of [Number, \"extra\", {d}]) list.push(x);"),
        format!("const list: any[] = ([Number] as any[]).concat([\"extra\", {d}]);"),
        format!("const list: any[] = [0, Number, \"extra\", {d}]; list.shift();"),
        format!("const list: any[] = [{d}, \"extra\", Number]; list.reverse();"),
        format!(
            "const list: any[] = []; list[at] = Number; list[at + 1] = \"extra\"; list[at + 2] = {d};"
        ),
        format!("const list: any = at ? JSON.parse(\"[]\") : [Number, \"extra\", {d}];"),
        format!(
            "const list: any = at ? (globalThis as any)[String(at)] : [Number, \"extra\", {d}];"
        ),
    ];
    let f = "Object.defineProperty";
    for list in lists {
        for call in [
            format!("Reflect.apply({f}, null, list);"),
            format!("{f}.apply(null, list);"),
            format!("{f}(...(list as [any, any, any]));"),
        ] {
            let src = format!(
                "export {{}};\nconst at: any = process.argv.length - 2;\n{list}\n{call}\nconst v: any = (Number as any).extra;\nconsole.log(v);\n"
            );
            let got = kinds(&src, "extra");
            assert!(got & K::FUNCTION != 0, "{got:#x}\n{src}");
        }
    }
}

#[test]
fn bound_values() {
    let args = ["Number", "\"extra\"", DESC];
    for n in 1..=3 {
        let (bound, rest) = (args[..n].join(", "), args[n..].join(", "));
        let f = format!("Object.defineProperty.bind(null, {bound})");
        for call in [
            format!("{f}({rest});"),
            format!("{f}.apply(null, [{rest}]);"),
            format!("Reflect.apply({f}, null, [{rest}]);"),
            format!("const list: any = [{rest}]; ({f} as any)(...list);"),
        ] {
            let src = format!(
                "export {{}};\n{call}\nconst v: any = (Number as any).extra;\nconsole.log(v);\n"
            );
            let got = kinds(&src, "extra");
            assert!(got & K::FUNCTION != 0, "{got:#x}\n{src}");
        }
    }
}

fn whole(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..Default::default()
    };
    crate::compute(&[(path, &hir)], &cfg)
}

fn escapes(pf: &ProgramFacts, key: &str) -> bool {
    pf.templates
        .iter()
        .filter(|t| t.display.starts_with("t.ts"))
        .find(|t| t.fields.iter().any(|f| f.key == key))
        .unwrap_or_else(|| panic!("no template with field {key}\n{}", pf.dump_text()))
        .escape
        .is_some()
}

#[test]
fn exposure() {
    for way in ways("Object.setPrototypeOf", "o, p") {
        let src = format!(
            "export {{}};\nconst o: any = {{ own: 1 }}; const p: any = {{ given: {{ deep: 2 }} }};
{way}\nconsole.log(o.own, o.given.deep);\n"
        );
        let pf = whole(&src);
        assert!(!escapes(&pf, "deep"), "{src}\n{}", pf.dump_text());
    }
}
