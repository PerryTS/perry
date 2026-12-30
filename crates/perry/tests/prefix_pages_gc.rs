//! The grow-on-use caches (`zeroed_cache::PrefixPages`) under moving
//! collections. The transition cache is driven to its full width with fresh
//! young keys while a seeded schedule interleaves minors and fulls with forced
//! evacuation and the evacuation verifier on; every object built through a
//! cached transition must read back its own keys and values, i.e. every hit
//! returned a live, forwarded `next_keys`. The second fixture runs the same
//! loop on a `perry/thread` worker while the main thread runs it too.
use std::path::PathBuf;

#[path = "support/gc_schedule.rs"]
mod gc_schedule;
#[path = "support/gc_verified_run.rs"]
mod gc_verified_run;
#[path = "support/gc_verify.rs"]
mod gc_verify;

const BODY: &str = r#"
function round(r: number, n: number): number {
  const objs: any[] = [];
  for (let i = 0; i < n; i++) {
    const o: any = {};
    o["p" + ((i * 31 + r) % 1500)] = i;
    o["q" + ((i * 17 + r * 7) % 1500)] = r;
    o["s" + ((i * 13 + r * 3) % 700)] = "v" + i;
    objs.push(o);
  }
  let bad = 0;
  for (let i = 0; i < n; i++) {
    const a = "p" + ((i * 31 + r) % 1500);
    const b = "q" + ((i * 17 + r * 7) % 1500);
    const c = "s" + ((i * 13 + r * 3) % 700);
    const o = objs[i];
    const ks = Object.keys(o);
    if (ks.length !== 3 || ks[0] !== a || ks[1] !== b || ks[2] !== c) bad++;
    if (o[a] !== i || o[b] !== r || o[c] !== "v" + i) bad++;
  }
  return bad;
}
function run(rounds: number, n: number): string {
  let bad = 0;
  for (let r = 0; r < rounds; r++) bad += round(r, n);
  return "bad " + bad + " objects " + rounds * n;
}
"#;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("perry_prefix_pages_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn check(name: &str, source: &str, expect: &str) {
    let scheduled = gc_schedule::run_env(1);
    let scheduled: Vec<(&str, &str)> = scheduled.iter().map(|(k, v)| (*k, v.as_str())).collect();
    for (moved_by, compile_env, run_env) in [
        ("schedule", gc_schedule::compile_env(), scheduled),
        ("forced", Vec::new(), vec![("PERRY_GC_FORCE_EVACUATE", "1")]),
    ] {
        let d = dir(name);
        let out = gc_verified_run::compile_and_run_verified(&d, source, &compile_env, &run_env);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            expect,
            "[{name} {moved_by}]"
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[test]
fn transition_cache_grows_to_full_width_under_moving_collections() {
    let source = format!("{BODY}\nconsole.log(run(16, 1500));\n");
    check("main", &source, "bad 0 objects 24000\n");
}

#[test]
fn transition_cache_grows_on_a_worker_while_main_grows_its_own() {
    let source = format!(
        "import {{ spawn }} from \"perry/thread\";\n{BODY}\n\
         const w = spawn(() => run(12, 1500));\n\
         const m = run(12, 1500);\n\
         w.then((wv: string) => console.log(\"main \" + m + \" / worker \" + wv));\n"
    );
    check(
        "worker",
        &source,
        "main bad 0 objects 18000 / worker bad 0 objects 18000\n",
    );
}
