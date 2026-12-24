//! `module.syncBuiltinESMExports()` copies what a node module's `default`
//! export holds into the module's ESM namespace: a member the program
//! replaced is what a named import or a namespace import reads from then on.
use super::*;

/// The program replaces `path.join` by a function that gives an object of
/// class `Q`, runs `sync`, and reads `.y` of what `read` gives.
fn replaced(sync: &str, read: &str) -> ProgramFacts {
    facts(&format!(
        r#"
        import path, {{ join }} from "node:path";
        import * as ns from "node:path";
        import mod, {{ syncBuiltinESMExports }} from "node:module";
        class Q {{ y = 1; }}
        (path as any).join = () => new Q();
        {sync}
        const r: any = {read};
        console.log(r.y);
    "#
    ))
}

/// Every form of the ESM read sees the replacement after every form of the
/// call.
#[test]
fn a_sync_gives_the_esm_namespace_the_replacement() {
    for sync in [
        "syncBuiltinESMExports();",
        "(mod as any).syncBuiltinESMExports();",
        "const f: any = syncBuiltinESMExports; f();",
        "[0].forEach(syncBuiltinESMExports as any);",
        "setTimeout(syncBuiltinESMExports as any, 1);",
    ] {
        for read in ["(join as any)(\"a\")", "(ns as any).join(\"a\")"] {
            let pf = replaced(sync, read);
            let y = site(&pf, "y");
            assert!(
                y.top || y.receivers.iter().any(|r| r.ends_with(":Q")),
                "{sync} {read}\n{}",
                pf.dump_text()
            );
        }
    }
}

/// Control: without a sync the namespace keeps the realm's own function.
#[test]
fn without_a_sync_the_esm_namespace_keeps_the_built_in() {
    let pf = replaced("", "(ns as any).join(\"a\")");
    let y = site(&pf, "y");
    assert!(
        !y.top && !y.receivers.iter().any(|r| r.ends_with(":Q")),
        "{}",
        pf.dump_text()
    );
}
