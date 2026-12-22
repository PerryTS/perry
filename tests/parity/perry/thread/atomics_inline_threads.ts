// The inline Atomics arms (one seq_cst instruction per call on a declared
// integer typed array) and plain SharedArrayBuffer views stay exact across
// `perry/thread` agents, round after round: read-modify-write totals with
// wraparound, a compareExchange lock guarding plain element writes, and
// message passing through an Atomics.store / Atomics.load flag. Node's worker
// model differs, so the output is committed in tests/parity/expected/.
import { spawn } from "perry/thread";

const T = 8;
const ROUNDS = 25;
const N = 4000;
const ids = Array.from({ length: T }, (_, i) => i);

function addAll(a: Int32Array, u: Uint32Array, b: BigInt64Array, n: number): number {
  let seen = 0;
  for (let i = 0; i < n; i++) {
    Atomics.add(a, i & 3, 1);
    Atomics.sub(u, 0, 3);
    Atomics.add(b, 0, 5n);
    Atomics.xor(a, 4, 1 << (i & 7));
    seen = (seen + Atomics.load(a, i & 3)) >>> 0;
  }
  return seen;
}

function lockedBump(lock: Int32Array, plain: Int32Array, n: number): void {
  for (let i = 0; i < n; i++) {
    while (Atomics.compareExchange(lock, 0, 0, 1) !== 0) {}
    plain[i & 7] = plain[i & 7] + 1;
    plain[8] = plain[8] + 2;
    Atomics.store(lock, 0, 0);
  }
}

function produce(flag: Int32Array, data: Int32Array, n: number): void {
  for (let r = 1; r <= n; r++) {
    while (Atomics.load(flag, 0) !== 0) {}
    for (let k = 0; k < data.length; k++) data[k] = r * 10 + k;
    Atomics.store(flag, 0, r);
  }
}

function consume(flag: Int32Array, data: Int32Array, n: number): number {
  let bad = 0;
  for (let r = 1; r <= n; r++) {
    while (Atomics.load(flag, 0) !== r) {}
    for (let k = 0; k < data.length; k++) if (data[k] !== r * 10 + k) bad++;
    Atomics.store(flag, 0, 0);
  }
  return bad;
}

async function main() {
  let wrong = 0;
  for (let round = 0; round < ROUNDS; round++) {
    const sab = new SharedArrayBuffer(64);
    await Promise.all(
      ids.map(() =>
        spawn(() => addAll(new Int32Array(sab, 0, 8), new Uint32Array(sab, 32, 2), new BigInt64Array(sab, 48, 2), N)),
      ),
    );
    const a = new Int32Array(sab, 0, 8);
    const u = new Uint32Array(sab, 32, 2);
    const b = new BigInt64Array(sab, 48, 2);
    const ok =
      a[0] === (T * N) / 4 && a[1] === (T * N) / 4 && a[2] === (T * N) / 4 && a[3] === (T * N) / 4 &&
      a[4] === 0 && u[0] === (2 ** 32 - ((3 * T * N) % 2 ** 32)) % 2 ** 32 && b[0] === BigInt(5 * T * N);
    if (!ok) {
      wrong++;
      console.log("rmw round", round, Array.from(a).join(","), u[0], b[0]);
    }

    const lockBuf = new SharedArrayBuffer(64);
    await Promise.all(
      ids.map(() => spawn(() => (lockedBump(new Int32Array(lockBuf, 0, 1), new Int32Array(lockBuf, 16, 9), N), 0))),
    );
    const plain = new Int32Array(lockBuf, 16, 9);
    if (plain[8] !== 2 * T * N || Array.from(plain.subarray(0, 8)).some((v) => v !== (T * N) / 8)) {
      wrong++;
      console.log("lock round", round, Array.from(plain).join(","));
    }

    const mp = new SharedArrayBuffer(4 + 4 * 16 + 12);
    const results = await Promise.all([
      spawn(() => (produce(new Int32Array(mp, 0, 1), new Int32Array(mp, 4, 16), 200), 0)),
      spawn(() => consume(new Int32Array(mp, 0, 1), new Int32Array(mp, 4, 16), 200)),
    ]);
    if (results[1] !== 0) {
      wrong++;
      console.log("message round", round, results[1]);
    }
  }
  console.log("rounds", ROUNDS, "agents", T, "wrong", wrong);
}
main();
