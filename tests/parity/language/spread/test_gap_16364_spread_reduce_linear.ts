// #16364 (#14976): a reducer that rebuilds its state with `{ ...state, [k]: v, ... }`
// must cost the same per step however long the chain runs. The state keeps a
// fixed set of 14 keys, so every step copies the same amount of data.
//
// The check compares two runs of the same total work: four chains of N steps
// against one chain of 4N steps. Linear work gives a ratio near 1 on any
// machine; a per-step cost that grows with the chain gives about 4 (and more as
// N grows). The limit, 2.5, sits between the two. Timings are the minimum of up
// to three repeats, and only the verdict is printed on success, so the output
// is the same on Node and Perry.

function chain(n: number): any {
  let state: any = {};
  for (let i = 0; i < n; i++) {
    const k = "k" + (i % 12);
    state = { ...state, [k]: (state[k] ?? 0) + 1, last: k, count: (state.count ?? 0) + 1 };
  }
  return state;
}

function timed(f: () => void): number {
  const t0 = performance.now();
  f();
  return performance.now() - t0;
}

const N = 8000;
const LIMIT = 2.5;
let result: any = chain(N); // warm-up
let shortMs = Infinity;
let longMs = Infinity;
const started = performance.now();
for (let rep = 0; rep < 3; rep++) {
  shortMs = Math.min(shortMs, timed(() => {
    for (let j = 0; j < 4; j++) result = chain(N);
  }));
  longMs = Math.min(longMs, timed(() => {
    result = chain(4 * N);
  }));
  // A quadratic build spends seconds here; one or two repeats already decide.
  if (performance.now() - started > 2500) break;
}

console.log("keys", Object.keys(result).length, "count", result.count, "k0", result.k0, "k11", result.k11, "last", result.last);
const ratio = longMs / Math.max(shortMs, 0.5);
if (ratio <= LIMIT) {
  console.log("spread_reduce: per-step cost is flat from " + N + " to " + 4 * N + " steps");
} else {
  console.log(
    "spread_reduce: per-step cost grows with the chain: 4 x " + N + " steps took " + shortMs.toFixed(1) +
      " ms, 1 x " + 4 * N + " steps took " + longMs.toFixed(1) + " ms (ratio " + ratio.toFixed(2) +
      ", limit " + LIMIT + ")",
  );
}
