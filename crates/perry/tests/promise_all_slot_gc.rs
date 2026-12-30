//! R-ALL-SLOT under moving collections: a pending Promise.all element holds
//! its reaction in its own slot (result promise edge + state word). The
//! program allocates between attach and settle, between settle and the
//! element jobs, and moves the record to the owned-state list (a later
//! `then`/`await` on the element) and to a closure pair (an async generator
//! step) while collections run. The evacuation verifier checks every move.
use std::path::PathBuf;

#[path = "support/gc_schedule.rs"]
mod gc_schedule;
#[path = "support/gc_verified_run.rs"]
mod gc_verified_run;
#[path = "support/gc_verify.rs"]
mod gc_verify;

const SOURCE: &str = r#"
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}
function churn(n: number): number {
  let keep: number[][] = [];
  let s = 0;
  for (let i = 0; i < n; i++) {
    const a = new Array(32).fill(i);
    if (i % 3 === 0) keep.push(a);
    if (keep.length > 64) keep = [];
    s += a[5];
  }
  return s + keep.length;
}
async function leaf(gate: Promise<void>, i: number): Promise<number> {
  await gate;
  return i;
}
async function* gen(p: Promise<number>) {
  const v = yield p;
  return v;
}
async function main() {
  let total = 0;
  for (let round = 0; round < 40; round++) {
    const ds = Array.from({ length: 12 }, () => deferred<number>());
    const gate = deferred<void>();
    const all = Promise.all([...ds.filter((_, i) => i !== 5).map((d) => d.promise), leaf(gate.promise, round), round]);
    const shared = Promise.all([ds[0].promise, ds[1].promise]);
    const later = ds[2].promise.then((v) => v * 2);
    const awaited = (async () => (await ds[3].promise) + 1)();
    const it = gen(ds[4].promise);
    const step = it.next();
    const failing = Promise.all([ds[5].promise, deferred<number>().promise]).catch((e) => -e);
    churn(2000);
    ds.forEach((d, i) => {
      if (i === 5) d.reject(round + 1);
      else d.resolve(round + i);
      churn(50);
    });
    gate.resolve();
    churn(2000);
    const vs = await all;
    const sv = await shared;
    const r = (await step).value as number;
    total += vs.reduce((x, y) => x + y, 0) + sv[0] + sv[1] + (await later) + (await awaited) + r + (await failing);
  }
  console.log("total " + total);
}
main();
"#;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("perry_all_slot_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn promise_all_slot_reactions_survive_scheduled_collections() {
    let d = dir("scheduled");
    let compile_env = gc_schedule::compile_env();
    let run_env: Vec<(&str, String)> = gc_schedule::run_env(1);
    let run_env: Vec<(&str, &str)> = run_env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let out = gc_verified_run::compile_and_run_verified(&d, SOURCE, &compile_env, &run_env);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "total 16960\n");
    let _ = std::fs::remove_dir_all(&d);
}
