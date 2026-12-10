//! A construct-only function's `this` is not the global object only while no
//! run-time property key can recover the function from one of its instances:
//! `instance["constr" + "uctor"]` is the function, and a detached call of it
//! runs with the global object as `this` (#15155).

use super::tests::detect_for_source;

const EDGE: &str = "function Edge(cfg) { cfg.add(this); }";

fn global_escapes(source: &str) -> bool {
    let ctx = detect_for_source(source);
    ctx.uses_global_reflect && ctx.uses_global_websocket
}

#[test]
fn runtime_assembled_constructor_key_on_an_instance_reaches_the_global() {
    for tail in [
        // The issue's shape: the key is assembled at run time.
        r#"const g = new Edge({ add() {} })["constr" + "uctor"]; g({ add() {} });"#,
        r#"const k = "constr" + "uctor"; const g = new Edge({ add() {} })[k]; g({ add() {} });"#,
    ] {
        let source = format!("{EDGE} {tail}");
        assert!(global_escapes(&source), "{source}");
    }
}

#[test]
fn computed_destructuring_and_reflect_get_on_an_instance_reach_the_global() {
    for tail in [
        r#"const k = "constr" + "uctor"; const { [k]: g } = new Edge({ add() {} }); g({ add() {} });"#,
        r#"let g; const k = "constr" + "uctor"; ({ [k]: g } = new Edge({ add() {} })); g({ add() {} });"#,
        r#"const g = Reflect.get(new Edge({ add() {} }), "constr" + "uctor"); g({ add() {} });"#,
        r#"const k = "constr" + "uctor"; const g = Reflect.get(new Edge({ add() {} }), k); g({ add() {} });"#,
    ] {
        let source = format!("{EDGE} {tail}");
        assert!(global_escapes(&source), "{source}");
    }
}

#[test]
fn an_alias_of_the_instance_carries_the_computed_key_to_it() {
    for tail in [
        // Through locals, a conditional and an array element.
        r#"const e = new Edge({ add() {} }); const a = e; const g = a["constr" + "uctor"]; g({ add() {} });"#,
        r#"let a; a = new Edge({ add() {} }); const b = process.argv.length > 9 ? null : a; const g = b["constr" + "uctor"]; g({ add() {} });"#,
        r#"const box = [new Edge({ add() {} })]; const g = box[0]["constr" + "uctor"]; g({ add() {} });"#,
        // Read before the alias is declared, through a closure.
        r#"function get() { return a["constr" + "uctor"]; } const a = new Edge({ add() {} }); get()({ add() {} });"#,
        // Handed to a function whose parameter is indexed: the instance
        // escaped, and the parameter is an unknown receiver.
        r#"function pick(o, k) { return o[k]; } const g = pick(new Edge({ add() {} }), "constr" + "uctor"); g({ add() {} });"#,
        // Through the prototype.
        r#"const p = new Edge({ add() {} }).__proto__; const g = p["constr" + "uctor"]; g({ add() {} });"#,
    ] {
        let source = format!("{EDGE} {tail}");
        assert!(global_escapes(&source), "{source}");
    }
}

/// A run-time key on a receiver no instance reaches leaves the function
/// construct-only: indexing an unrelated array or parameter is not a way to
/// recover it.
#[test]
fn an_unrelated_computed_key_keeps_construct_only() {
    for source in [
        "function Edge(cfg) { this.a = 1; cfg.add(this); } const e = new Edge({ add(o) { console.log(o); } }); const xs = [1, 2, 3]; for (let i = 0; i < xs.length; i++) console.log(xs[i] + e.a);",
        "function Edge(cfg) { this.a = 1; cfg.add(this); } const e = new Edge({ add(o) { console.log(o); } }); const table = { x: 1, y: 2 }; const k = process.argv[2]; console.log(table[k], e.a);",
    ] {
        let ctx = detect_for_source(source);
        assert!(
            !ctx.uses_global_reflect && !ctx.uses_global_websocket,
            "{source}"
        );
    }
}
