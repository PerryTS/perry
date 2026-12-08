//! A shaped computed key reaching `Object.prototype` reads every method its
//! shape can spell (SOUND1 finding 2).
use super::*;

/// Proven, and how many receivers the witness read has: the getter the
/// shaped key installs replaces `cell` with `{}`, which the solver follows
/// (receivers {Cell, {}}), so the read is exact either way (TESTRULE1 B6).
fn witness_proven(src: &str) -> (bool, usize) {
    let pf = facts(src);
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "witness").collect();
    assert_eq!(sites.len(), 1, "{src}\n{}", pf.dump_text());
    let verdict = &sites[0].verdict;
    assert!(
        !matches!(verdict, Verdict::No(why) if why.starts_with("dead site")),
        "{src}: {verdict:?}",
    );
    (!matches!(verdict, Verdict::No(_)), sites[0].receivers.len())
}

#[test]
fn shaped_key_reads_object_proto_methods_it_can_spell() {
    let setup = r#"
        class Cell { witness = 1; }
        let cell: any = new Cell();
        const t: any = {};
        const s: string = String(process.argv[2]);
    "#;
    // The getter replaces `cell` when `t.y` runs it.
    for (key, receivers) in [
        // Spells `__defineGetter__`: the getter is installed and runs.
        ("\"__define\" + s", 2),
        ("s + \"Getter__\"", 2),
        // The named call, as before.
        ("\"__defineGetter__\"", 2),
        // No Object.prototype method has this shape: the call throws.
        ("\"zz\" + s", 1),
    ] {
        let src = format!(
            "{setup}try {{ t[{key}](\"y\", function () {{ cell = {{}}; return 0; }}); }} catch (e) {{}}\
             void t.y;\nconsole.log(cell.witness);"
        );
        assert_eq!(witness_proven(&src), (true, receivers), "{key}");
    }
}
