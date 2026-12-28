//! R-RUN-OWN (`gen::run_own`, `derive::template::order`): the runtime may
//! run the body of a CommonJS module again, also inside an earlier run, so
//! a declared key added there is in enumeration order only when it and every
//! later key are written by that body on objects born in the same run.

use super::*;

/// The wrapper the compiler puts around a CommonJS body, with `a` and `b`
/// as the declared keys of its `exports`.
fn wrapped(before: &str, body: &str, after: &str) -> String {
    format!(
        r#"
        const cache = __perry_declared_keys("/ro-a.js");
        __perry_cjs_install(cache, undefined);
        let seen: any; let again: any;
        {before}
        const _cjs = (function () {{
            function factory() {{
                const rec = {{ exports: __perry_declared_keys_object("a", "b"), id: "/ro-a.js", loaded: false }};
                again = rec;
                __perry_register_path_module_partial("/ro-a.js", rec, factory);
                var module = rec;
                var exports: any = rec.exports;
                var c: any = cache;
                c["/ro-a.js"] = rec;
                {body}
                return rec.exports;
            }}
            return factory();
        }})();
        {after}
        console.log(_cjs.a, _cjs.b, Object.keys(_cjs).join());
    "#
    )
}

/// Is `a` of the exports object proven to be added before `b`?
fn in_order(pf: &ProgramFacts) -> bool {
    let t = pf
        .templates
        .iter()
        .find(|t| t.display.contains("__PerryDeclaredKeysObject"))
        .unwrap_or_else(|| panic!("no exports template\n{}", pf.dump_text()));
    t.prefix_stable && field(t, "a").slot == Some(0)
}

fn sabotaged(src: &str, name: &str) -> ProgramFacts {
    facts_with(
        src,
        FactsConfig {
            sabotage: Some(name.into()),
            ..FactsConfig::default()
        },
    )
}

fn proves(body: &str) {
    let pf = facts(&wrapped("", body, ""));
    assert!(
        in_order(&pf),
        "expected in order: {body}\n{}",
        pf.dump_text()
    );
}

fn refuses(before: &str, body: &str, after: &str) {
    let pf = facts(&wrapped(before, body, after));
    assert!(
        !in_order(&pf),
        "expected NOT in order: {before} | {body} | {after}\n{}",
        pf.dump_text()
    );
}

#[test]
fn stores_of_one_run_keep_their_order() {
    proves("exports.a = 1; exports.b = 2;");
    proves("module.exports.a = 1; module.exports.b = 2;");
    proves("exports.a = 1; module.exports.b = 2;");
    proves("const e = exports; e.a = 1; exports.b = 2;");
    proves("exports.a = 1; for (let i = 0; i < 3; i++) exports.b = i;");
    proves("if (seen) exports.a = 1; try { exports.b = 2; } catch (e) { console.log(e); }");
    refuses("", "exports.b = 2; exports.a = 1;", "");
    refuses(
        "",
        "for (let i = 0; i < 3; i++) exports.a = i; exports.b = 2;",
        "",
    );
}

/// The object a run writes may be the one an earlier run made: a local or
/// the record's `exports` that got it back, or another name for it.
#[test]
fn an_object_of_another_run_has_no_order() {
    // Run 2 takes the object of run 1 back into `exports`.
    let local = wrapped(
        "",
        "if (seen) exports = seen; if (seen) exports.a = 1; if (!seen) { seen = exports; exports.b = 2; }",
        "",
    );
    assert!(!in_order(&facts(&local)));
    assert!(in_order(&sabotaged(&local, "runown-written")));
    // Another function puts it into the record of run 2.
    let record = wrapped(
        "function swap(m: any) { m.exports = seen; }",
        "if (seen) swap(module); if (seen) module.exports.a = 1; if (!seen) { seen = module.exports; module.exports.b = 2; }",
        "",
    );
    assert!(!in_order(&facts(&record)));
    assert!(in_order(&sabotaged(&record, "runown-record")));
    // Run 2, inside run 1, writes the exports of run 1 first.
    let nested = wrapped(
        "",
        "const kept = seen; seen = exports; if (!kept) exports.a = 1; if (kept) kept.b = 2;",
        "",
    );
    assert!(!in_order(&facts(&nested)));
    assert!(in_order(&sabotaged(&nested, "runown-first")));
}

/// An object of the module's own scope outlives a run: run 1 adds `b`, run 2
/// adds `a`.
#[test]
fn an_object_outside_the_body_has_no_order_across_runs() {
    let src = |extra: &str| {
        wrapped(
            "const o: any = __perry_declared_keys_object(\"k1\", \"k2\"); let n = 0;",
            "n++; if (n === 2) o.k1 = 1; if (n === 1) o.k2 = 2;",
            extra,
        )
    };
    let k1 = |pf: &ProgramFacts| {
        let t = pf
            .templates
            .iter()
            .find(|t| t.birth_keys == ["k1", "k2"])
            .expect("template");
        t.prefix_stable && field(t, "k1").slot == Some(0)
    };
    for extra in [
        "console.log(o.k1, o.k2);",
        "console.log(o.k1, o.k2); cache[\"/ro-a.js\"] = undefined;",
        "console.log(o.k1, o.k2); delete cache[\"/ro-a.js\"];",
    ] {
        let pf = facts(&src(extra));
        assert!(!k1(&pf), "{extra}\n{}", pf.dump_text());
    }
    assert!(k1(&sabotaged(
        &src("console.log(o.k1, o.k2);"),
        "runown-once"
    )));
}

/// Every kind of writer of a later key is either a writer the rule asks or
/// takes the layout away.
#[test]
fn every_kind_of_writer_of_a_later_key_refuses() {
    let own = "exports.a = 1; exports.b = 2;";
    proves(own);
    for w in [
        // an unknown key
        "o[String(Math.random())] = 1;",
        "o[k] = 1;",
        "o.b = 1;",
        "Object.defineProperty(o, \"b\", { value: 1, configurable: true, enumerable: true, writable: true });",
        "Object.defineProperties(o, { b: { value: 1, configurable: true, enumerable: true, writable: true } });",
        "Reflect.defineProperty(o, \"b\", { value: 1, configurable: true, enumerable: true, writable: true });",
        "Reflect.set(o, \"b\", 1);",
        "Object.assign(o, { b: 1 });",
        "Object.assign(o, JSON.parse(process.argv[2]));",
        // an accessor, a class
        "Object.defineProperty(o, \"b\", { get() { return 1; }, configurable: true });",
        "Object.defineProperties(o, { b: { get() { return 1; }, configurable: true } });",
        "o.__defineGetter__(\"b\", () => 1);",
        "o.b = class { x = 1; };",
        "class K { static set(t: any) { t.b = K; } } K.set(o);",
    ] {
        let w = w.to_string();
        // Before the run's own stores, on the object of whichever run.
        refuses(
            &format!("function late(o: any, k: any) {{ {w} }}"),
            &format!("if (seen) late(seen, process.argv[3]); seen = exports; {own}"),
            "",
        );
        // In the body itself, on the object of an earlier run.
        refuses(
            "",
            &format!(
                "const o: any = seen, k: any = process.argv[3]; if (o) {{ {w} }} seen = exports; {own}"
            ),
            "",
        );
    }
}

/// A store whose receiver the solve does not know: the object left the
/// program, so its layout is not proven at all.
#[test]
fn a_store_through_an_unknown_receiver_refuses() {
    let src = unseen(&wrapped(
        "declare const host: any; host.keep(null);",
        "host.keep(exports); host.kept().b = 1; exports.a = 1; exports.b = 2;",
        "",
    ));
    let pf = facts(&src);
    assert!(!in_order(&pf), "{}", pf.dump_text());
}

/// The record's `exports` read back is the object it was born with only
/// while nothing may write the record.
#[test]
fn every_kind_of_writer_of_the_record_refuses() {
    for w in [
        "m.exports = seen;",
        "m[k] = seen;",
        "Object.defineProperty(m, \"exports\", { value: seen });",
        "Object.defineProperties(m, { exports: { value: seen } });",
        "Object.assign(m, { exports: seen });",
        "Reflect.set(m, \"exports\", seen);",
        "Object.defineProperty(m, \"exports\", { get() { return seen; } });",
    ] {
        refuses(
            &format!("function swap(m: any, k: any) {{ {w} }}"),
            "if (seen) swap(module, process.argv[3]); seen = seen || exports; module.exports.a = 1; module.exports.b = 2;",
            "",
        );
    }
}

/// The value the record is born with counts only when the run made it.
#[test]
fn a_record_born_with_an_older_object_refuses() {
    let src = |value: &str| {
        wrapped(
            "const shared: any = __perry_declared_keys_object(\"a\", \"b\");",
            "exports.a = 1; exports.b = 2;",
            "console.log(shared.a);",
        )
        .replace(
            "exports: __perry_declared_keys_object(\"a\", \"b\"),",
            &format!("exports: {value},"),
        )
    };
    let pf = facts(&src("shared"));
    assert!(!in_order(&pf), "{}", pf.dump_text());
}

/// A body called once inside the run: its stores are of that run. Not an
/// async or generator body, nor one whose call stands in another statement
/// list, nor a parameter of its own that shadows the object.
#[test]
fn a_nested_body_counts_only_called_in_the_same_statement_list() {
    let two = "exports.a = 1; exports.b = 2;";
    proves(&format!("(function () {{ {two} }})();"));
    proves(&format!("(() => {{ {two} }})();"));
    refuses("", &format!("(async function () {{ {two} }})();"), "");
    refuses("", &format!("(async () => {{ await 0; {two} }})();"), "");
    refuses("", &format!("(function* () {{ {two} }})().next();"), "");
    refuses(
        "",
        &format!("if (!seen) {{ (function () {{ {two} }})(); }}"),
        "",
    );
    refuses(
        "",
        &format!("try {{ (function () {{ {two} }})(); }} finally {{ seen = 1; }}"),
        "",
    );
    refuses(
        "",
        &format!("for (const x of [1, 2]) (function () {{ {two} }})();"),
        "",
    );
    refuses(
        "",
        &format!("(function (exports: any) {{ {two} }})(seen || exports); seen = exports;"),
        "",
    );
    refuses(
        "",
        "(function (e: any) { e.a = 1; e.b = 2; var e: any = {}; })(seen || exports); seen = exports;",
        "",
    );
    // The two stores in two bodies.
    refuses("", "exports.a = 1; (function () { exports.b = 2; })();", "");
}

/// A declaration in the head of a loop is a second value of the name.
#[test]
fn a_name_declared_again_refuses() {
    refuses(
        "",
        "for (var exports: any = seen || exports; !seen; ) seen = exports; exports.a = 1; exports.b = 2;",
        "",
    );
    refuses(
        "",
        "x: for (var exports: any = seen || exports; !seen; ) seen = exports; exports.a = 1; exports.b = 2;",
        "",
    );
    refuses(
        "",
        "if (seen) { var exports: any = seen; } seen = exports; exports.a = 1; exports.b = 2;",
        "",
    );
}

/// Two modules: a run of a reloaded body is not over before another module's
/// evaluation, however the modules depend on each other.
#[test]
fn a_run_has_no_order_against_another_module() {
    let mods = [
        (
            "obj",
            "export const o: any = __perry_declared_keys_object(\"k1\", \"k2\");".to_string(),
        ),
        (
            "lib",
            format!(
                "import {{ o }} from \"./obj\";\n{}",
                wrapped("", "o.k1 = 1;", "")
            ),
        ),
        (
            "main",
            "import \"./lib\";\nimport { o } from \"./obj\";\no.k2 = 2;\nconsole.log(o.k1, o.k2);"
                .to_string(),
        ),
    ];
    let hirs: Vec<(String, perry_hir::Module)> = mods
        .iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &path).expect("lowers");
            for imp in &mut hir.imports {
                if let Some(n) = imp.source.strip_prefix("./") {
                    imp.resolved_path = Some(format!("{n}.ts"));
                }
            }
            (path, foreign_bare(hir))
        })
        .collect();
    let list: Vec<(String, &perry_hir::Module)> =
        hirs.iter().map(|(p, h)| (p.clone(), h)).collect();
    let k1 = |sabotage: Option<&str>| {
        let pf = compute(
            &list,
            &FactsConfig {
                sabotage: sabotage.map(Into::into),
                ..FactsConfig::default()
            },
        );
        let t = pf
            .templates
            .iter()
            .find(|t| t.birth_keys == ["k1", "k2"])
            .expect("template");
        (
            t.prefix_stable && field(t, "k1").slot == Some(0),
            pf.dump_text(),
        )
    };
    let (proven, dump) = k1(None);
    assert!(!proven, "{dump}");
    let (proven, dump) = k1(Some("runown-other"));
    assert!(proven, "{dump}");
}
