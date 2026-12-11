//! FinalizationRegistry cleanup runs as one job per registry (R-REGISTRY-JOB). The job holds only
//! its registry and re-reads the registry and its cells after every callback. With every
//! collection evacuating (callbacks call gc() and allocate) every recorded cell is delivered once
//! with its own held value, cells unregistered by an earlier callback are not delivered, and the
//! evacuation verifier finds nothing.
//!
//! The seeded schedule (`Verify::Scheduled`) is not used: under it any program whose cleanup
//! callbacks run aborts with a stale forwarded pointer in an old object, on main before this rule
//! too (64f5fd67e9, also with a counting-only callback).

#[path = "support/gc_verify.rs"]
mod gc_verify;

const SOURCE: &str = r#"
declare function gc(): void;
const N = 300;
type Held = { r: number; n: number; pad: number[] };
const seen: Set<number>[] = [new Set(), new Set(), new Set()];
const tokens: object[][] = [[], [], []];
const unregistered = [0, 0, 0];
let dup = 0;
let bad = 0;
const regs: FinalizationRegistry<Held>[] = [];
for (let r = 0; r < 3; r++) {
  regs.push(new FinalizationRegistry<Held>((h) => {
    if (h.r !== r || h.pad[0] !== h.n || h.pad[1] !== h.n + 1) bad++;
    if (seen[r].has(h.n)) dup++;
    seen[r].add(h.n);
    const junk: number[][] = [];
    for (let i = 0; i < 20; i++) junk.push([i, h.n, i * 2]);
    if (h.n % 50 === 0) gc();
    if (h.n % 7 === 0 && regs[r].unregister(tokens[r][(h.n + 1) % N])) unregistered[r]++;
  }));
}
(function setup() {
  for (let r = 0; r < 3; r++) {
    for (let n = 0; n < N; n++) {
      const token = { t: n };
      tokens[r].push(token);
      regs[r].register({ r: r, n: n }, { r: r, n: n, pad: [n, n + 1] }, token);
    }
  }
})();
gc();
const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
(async () => {
  for (let i = 0; i < 10; i++) { await wait(5); gc(); }
  for (let r = 0; r < 3; r++) console.log("r" + r + " " + (seen[r].size + unregistered[r] === N));
  console.log("dup " + dup + " bad " + bad);
})();
"#;

#[test]
fn finreg_registry_jobs_deliver_every_cell_once_under_forced_evacuation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let schedule = gc_verify::Verify::Forced;
    let run_env = schedule.run_env();
    let run_env: Vec<(&str, &str)> = run_env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let out =
        gc_verify::compile_and_run_verified(dir.path(), SOURCE, &schedule.compile_env(), &run_env);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "r0 true\nr1 true\nr2 true\ndup 0 bad 0\n"
    );
}
