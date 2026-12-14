//! Rule R-SPAWN (lane SPAWN1): a `child_process` function the HIR lowers to
//! its own construct (`Expr::ChildProcessSpawn`, `...SpawnSync`,
//! `...ExecFile`, `...ExecFileSync`) is the call of the module member's
//! realm value, whose declaration (perry-runtime child_process/reactor.rs
//! and exec.rs; node 26 lib/child_process.js normalizeSpawnArguments)
//! says what it does to its operands: the options' own values are read
//! once (their getters run), `env` is enumerated and each value
//! ToString'd, the args' elements are ToString'd, a callback is called
//! with (null | the error, stdout, stderr). Nothing of the operands
//! escapes and no builtin prototype may be written. Before the rule the
//! operands were sent to unmodeled code, which held the realm
//! (`Function.prototype.bind` / Array / Object.prototype "may be
//! written"). `PERRY_FACTS_SPAWN=0` (sabotage `spawn`) is the control.
use super::*;
use crate::model::prim;
use crate::FactsConfig;

/// Each import form a program names the functions by: the named import
/// (`node:` and bare), a namespace import's member, the module object
/// `require` returns.
const FORMS: [(&str, &str); 4] = [
    (
        "import { spawn, spawnSync, execFile, execFileSync } from \"node:child_process\";",
        "",
    ),
    (
        "import { spawn, spawnSync, execFile, execFileSync } from \"child_process\";",
        "",
    ),
    ("import * as cp from \"node:child_process\";", "cp."),
    ("const cp = require(\"child_process\");", "cp."),
];

/// The four calls Freehand-tui makes (src/bash.ts, mcp.ts, cli.ts,
/// snapshots.ts): env built from process.env, stdio arrays, a callback.
fn program(import: &str, ns: &str) -> String {
    format!(
        r#"
        {import}
        const env: any = {{ ...process.env, TERM: "dumb" }};
        const c: any = {ns}spawn("bash", ["-c", "true"], {{ cwd: "/", env, detached: true, stdio: ["ignore", "pipe", "pipe"] }});
        c.on("close", (code: any) => console.log(code));
        const r: any = {ns}spawnSync("npm", ["-v"], {{ stdio: "inherit" }});
        console.log(r.status);
        {ns}execFile("git", ["init"], {{ encoding: "utf8", env }}, (e: any, out: any) => console.log(e, out));
        console.log({ns}execFileSync("git", ["status"], {{ encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }}));
    "#
    )
}

fn holds(pf: &ProgramFacts) -> Vec<String> {
    [
        &pf.fnproto_bind_written,
        &pf.fnproto_borrow_written,
        &pf.array_iteration_written,
        &pf.typed_metadata_written,
        &pf.array_methods_written,
        &pf.array_iterator_close_written,
    ]
    .into_iter()
    .flatten()
    .cloned()
    .collect()
}

fn off() -> FactsConfig {
    FactsConfig {
        sabotage: Some("spawn".into()),
        ..Default::default()
    }
}

/// R1: in every import form, the calls hold nothing of the realm.
#[test]
fn spawn_calls_hold_no_builtin_prototype() {
    for (import, ns) in FORMS {
        let pf = facts(&program(import, ns));
        let h = holds(&pf);
        assert!(h.is_empty(), "{import}: {h:?}");
    }
}

/// R1 control: with the rule off the operands reach unmodeled code and
/// the realm is held again (the named-import form Freehand-tui uses).
#[test]
fn spawn_calls_hold_the_realm_with_the_rule_off() {
    let pf = facts_with(&program(FORMS[0].0, FORMS[0].1), off());
    let h = holds(&pf);
    assert!(
        h.iter()
            .any(|w| w.contains("unmodeled HIR construct ChildProcess")),
        "{h:?}"
    );
}

/// R2: the options object does not escape: `o`'s method is not called
/// back by unknown code, so its parameter holds only what the program
/// passes. Red with the rule off.
fn keeps_options(cfg: FactsConfig) -> bool {
    let mut kept = true;
    for call in [
        "spawn(\"x\", [], o)",
        "spawnSync(\"x\", [], o)",
        "execFile(\"x\", [], o, () => {})",
        "execFileSync(\"x\", [], o)",
        "spawn(\"x\", o)",
    ] {
        let pf = facts_with(
            &format!(
                r#"
                import {{ spawn, spawnSync, execFile, execFileSync }} from "node:child_process";
                class Q {{ y = 1; }}
                const o: any = {{ cwd: "/", m(a: any) {{ return a.y; }} }};
                console.log({call});
                console.log(o.m(new Q()));
            "#
            ),
            cfg.clone(),
        );
        let y = site(&pf, "y");
        kept &= !y.top && y.receivers.iter().all(|r| r.ends_with(":Q"));
    }
    kept
}

#[test]
fn spawn_keeps_its_options() {
    assert!(keeps_options(FactsConfig::default()));
}

#[test]
fn spawn_options_escape_with_the_rule_off() {
    assert!(!keeps_options(off()));
}

/// R3: the copy `{ __proto__: null, ...options }` runs an own getter of
/// the options, and each `env` value is ToString'd: what they store is
/// seen (P's `x` and `z` are written after construction).
#[test]
fn spawn_runs_option_getters_and_env_to_string() {
    let pf = facts(
        r#"
        import { spawnSync } from "node:child_process";
        class P { x: any; z: any; constructor() { this.x = 1; this.z = 1; } }
        const p = new P();
        const v: any = { toString() { p.z = "s"; return "v"; } };
        const o: any = { get cwd() { p.x = "s"; return "/"; }, env: { V: v } };
        console.log(spawnSync("true", [], o).status);
        console.log(p.x, p.z);
    "#,
    );
    let t = tmpl(&pf, "P");
    assert!(
        !field(t, "x").readonly && !field(t, "z").readonly,
        "{}",
        pf.dump_text()
    );
}

/// R3: each element of args is ToString'd (validateArgumentNullCheck).
#[test]
fn spawn_args_elements_are_to_stringed() {
    let pf = facts(
        r#"
        import { spawn } from "node:child_process";
        class P { x: any; constructor() { this.x = 1; } }
        const p = new P();
        const a: any = { toString() { p.x = "s"; return "a"; } };
        spawn("echo", [a]);
        console.log(p.x);
    "#,
    );
    assert!(!field(tmpl(&pf, "P"), "x").readonly, "{}", pf.dump_text());
}

/// R4: spawnSync's result is a fresh record: `status` a Number or null
/// (the read also sees undefined today: the record's field read keeps the
/// absent arm; node always sets `status`),
/// `stdout` a string, a Buffer, null or undefined, `output` an Array or null
/// (a failed spawn has `output: null`; the absent-field arm shows as undefined).
#[test]
fn spawn_sync_result_fields_have_their_kinds() {
    let pf = facts(
        r#"
        import { spawnSync } from "node:child_process";
        function ps(v: any) { return v.qs; }
        function po(v: any) { return v.qo; }
        function pa(v: any) { return v.qa; }
        const r: any = spawnSync("ls", ["-l"], { encoding: "utf8" });
        console.log(ps(r.status), po(r.stdout), pa(r.output));
    "#,
    );
    let qs = site(&pf, "qs");
    assert!(
        !qs.top
            && qs.receiver_values.is_empty()
            && qs.receiver_prims & prim::NUM != 0
            && qs.receiver_prims & !(prim::NUM | prim::NULL | prim::UNDEF) == 0,
        "{qs:?}\n{}",
        pf.dump_text()
    );
    let qo = site(&pf, "qo");
    assert!(
        !qo.top && qo.receivers.iter().all(|r| r.contains("Buffer.prototype")),
        "{qo:?}"
    );
    let qa = site(&pf, "qa");
    assert!(
        !qa.top
            && qa.receivers.iter().any(|r| r.contains("Array"))
            && qa.receivers.iter().all(|r| {
                r.contains("Array")
                    || r.starts_with("primitive:null")
                    || r.starts_with("primitive:undefined")
            }),
        "{qa:?}"
    );
}

/// R5: execFile calls its callback with this = undefined and (null | the
/// error, stdout, stderr): stdout is a string or a Buffer; in every slot
/// the callback may sit in.
#[test]
fn exec_file_callback_params_have_their_kinds() {
    for call in [
        "execFile(\"git\", cb)",
        "execFile(\"git\", [\"init\"], cb)",
        "execFile(\"git\", [\"init\"], { encoding: \"utf8\" }, cb)",
    ] {
        let pf = facts(&format!(
            r#"
            import {{ execFile }} from "node:child_process";
            function cb(e: any, out: any, err: any) {{ console.log(out.qo); }}
            {call};
        "#
        ));
        let qo = site(&pf, "qo");
        assert!(
            !qo.top && qo.receivers.iter().all(|r| r.contains("Buffer.prototype")),
            "{call}: {qo:?}\n{}",
            pf.dump_text()
        );
    }
}
