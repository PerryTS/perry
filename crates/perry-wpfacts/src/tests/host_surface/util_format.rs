use super::*;

const HOOKS: &str = r#"
    const value: any = {
        inspectResult: "inspected",
        stringResult: "coerced",
        toString() { return this.stringResult; }
    };
    value[Symbol.for("nodejs.util.inspect.custom")] = function () {
        return this.inspectResult;
    };
"#;

fn solve(call: &str, manifest: Option<&str>) -> ([bool; 2], Vec<String>) {
    let source = format!("{HOOKS}\n{call}");
    let ast = perry_parser::parse_typescript(&source, "fmt.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "fmt", "fmt.ts").unwrap();
    let cfg = FactsConfig {
        host: manifest.map(|text| crate::host::load(&[("t-dom.json", text)], "macos").unwrap()),
        ..FactsConfig::default()
    };
    crate::topstop::capture_on();
    let facts = compute(&[("fmt.ts".into(), &hir)], &cfg);
    let stops = crate::topstop::take_captured();
    assert!(facts.body_reach.complete);
    let reached = ["inspectResult", "stringResult"].map(|key| {
        facts.sites.iter().any(|site| {
            site.key == key
                && !site.is_call
                && !site.receivers.is_empty()
                && site.verdict != Verdict::Dead
        })
    });
    (reached, stops)
}

#[test]
fn the_open_console_names_the_stopping_call() {
    let open = T_DOM.replace(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        r#"["open"]"#,
    );
    let (_, stops) = solve("console.error('%s', value);", Some(&open));
    assert!(
        stops.iter().any(|s| s.contains("t-dom:console.error")),
        "{stops:#?}"
    );
}

#[test]
fn the_declared_formatter_reaches_the_same_hooks_as_console_log() {
    for (args, expected) in [
        ("'plain', value", [true, false]),
        ("'%s', value", [true, true]),
        ("value, '%s'", [true, false]),
        ("'Unable to resolve platform.'", [false, false]),
    ] {
        let native = solve(&format!("console.log({args});"), None);
        let host = solve(&format!("console.error({args});"), Some(T_DOM));
        assert!(native.1.is_empty(), "{args}: {:?}", native.1);
        assert!(host.1.is_empty(), "{args}: {:?}", host.1);
        assert_eq!(native.0, expected, "{args}");
        assert_eq!(host.0, native.0, "{args}");
    }
}

#[test]
fn assert_skips_the_condition_and_time_log_coerces_the_label() {
    for (call, expected) in [
        ("console.assert(value);", [false, false]),
        ("console.assert(false, '%s', value);", [true, true]),
        ("console.assert(false, ...['%s', value]);", [true, true]),
        ("console.timeLog('label', '%s', value);", [true, true]),
    ] {
        let (reached, stops) = solve(call, Some(T_DOM));
        assert!(stops.is_empty(), "{call}: {stops:?}");
        assert_eq!(reached, expected, "{call}");
    }
    // time and timeLog have the same DOMString coercion. With no trailing
    // arguments, formatting in timeLog must add no observable read.
    let label = solve("console.time(value);", Some(T_DOM));
    assert!(label.1.is_empty() && label.0[1], "{label:?}");
    assert_eq!(solve("console.timeLog(value);", Some(T_DOM)), label);
}
