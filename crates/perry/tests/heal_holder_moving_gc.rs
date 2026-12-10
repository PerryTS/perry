//! R-HEAL-HOLDER end to end, under a moving collector: a class field
//! (`this.items`) and a closure capture name an Array a callee grew, so they
//! hold its forwarding stub; the generated heal arm stores the live head back
//! with the holder's own store. The holders are old (tenured by the first
//! churn) and the heads young, so after the heal only the generated barrier
//! gate (`emit_parent_may_need_remembering_check`) and the barrier entry it
//! guards remember the holder: the copying minors of the next churn must find
//! the head through that entry and rewrite the field. The fixture runs with
//! the default collector and with forced evacuation plus the evacuation
//! verifier, and must print what node prints.

use std::path::PathBuf;
use std::process::Command;

const SRC: &str = r#"
class Bag {
  items: number[];
  constructor(seed: number) {
    this.items = [seed, seed + 1, seed + 2];
  }
  total(): number {
    let s = 0;
    for (let i = 0; i < this.items.length; i++) s += this.items[i];
    return s + this.items[1];
  }
  put(i: number, v: number): void {
    this.items[i] = v;
  }
}
function grow(out: number[], n: number): void {
  for (let i = 0; i < n; i++) out.push(i * 3);
}
function churn(): number {
  let keep = 0;
  for (let i = 0; i < 200000; i++) {
    const o = { v: i, w: [i] };
    keep += o.w.length;
  }
  return keep;
}
const bags: Bag[] = [];
for (let i = 0; i < 8; i++) bags.push(new Bag(i));
const captured: number[] = [5, 6, 7];
const viaCapture = (): number => captured.length + captured[1];
churn();
churn();
let out = "";
for (let round = 0; round < 4; round++) {
  for (let b = 0; b < bags.length; b++) grow(bags[b].items, 40);
  grow(captured, 40);
  churn();
  let s = viaCapture();
  for (let b = 0; b < bags.length; b++) {
    bags[b].put(0, round);
    s += bags[b].total();
  }
  churn();
  s += viaCapture();
  for (let b = 0; b < bags.length; b++) s += bags[b].total() + bags[b].items.length;
  out += s + ",";
}
console.log(out);
"#;

/// node's output for `SRC`.
const EXPECTED: &str = "38114,75970,113826,151682,\n";

#[test]
fn healed_old_holders_keep_young_heads_through_moving_collections() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let binary = dir.path().join("main_bin");
    let ll_dir = dir.path().join("ll");
    std::fs::create_dir_all(&ll_dir).expect("ll dir");
    std::fs::write(&entry, SRC).expect("write fixture");

    let compile = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_perry")))
        .current_dir(dir.path())
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&binary)
        .arg("--no-cache")
        .arg("--no-auto-optimize")
        .env("PERRY_SAVE_LL", &ll_dir)
        // The evacuation verifier lives in the diagnostic collector body, which
        // is compiled in only if a GC diagnostics knob is on WHILE COMPILING.
        .env("PERRY_GC_VERIFY_EVACUATION", "1")
        .output()
        .expect("compile heal fixture");
    assert!(
        compile.status.success(),
        "compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );

    // Premise: the field heal is emitted, with its gated barrier, and it
    // resolves through the forwarding-only resolver.
    let ir: String = std::fs::read_dir(&ll_dir)
        .expect("read ll dir")
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("ll"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap_or_default())
        .collect();
    assert!(
        ir.contains("call i64 @js_array_forwarded_head("),
        "premise: a heal arm is emitted"
    );
    assert!(
        ir.contains("heal_field.barrier"),
        "premise: the field heal's gated barrier"
    );

    for (label, envs) in [
        ("default", &[][..]),
        (
            "forced evacuation",
            &[
                ("PERRY_GC_FORCE_EVACUATE", "1"),
                ("PERRY_GC_VERIFY_EVACUATION", "1"),
                // Makes the verifier print its pass line, which is asserted below.
                ("PERRY_GC_DIAG", "1"),
            ][..],
        ),
    ] {
        let mut run = Command::new(&binary);
        run.env_remove("PERRY_GC_FORCE_EVACUATE")
            .env_remove("PERRY_GC_VERIFY_EVACUATION")
            .env_remove("PERRY_GC_DIAG");
        for (k, v) in envs {
            run.env(k, v);
        }
        let out = run.output().expect("run heal fixture");
        assert!(
            out.status.success(),
            "{label}: fixture failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED, "{label}");
        if envs.contains(&("PERRY_GC_VERIFY_EVACUATION", "1")) {
            // A build without the diagnostic collector body verifies nothing
            // and prints no pass line: that must fail, not pass silently.
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                stderr
                    .lines()
                    .any(|l| l.starts_with("[gc-verify] minor=") && l.contains(" evacuation_ok ")),
                "{label}: the evacuation verifier never ran (compile with PERRY_GC_VERIFY_EVACUATION=1)\nstderr (tail):\n{}",
                stderr.lines().rev().take(20).collect::<Vec<_>>().join("\n")
            );
        }
    }
}
