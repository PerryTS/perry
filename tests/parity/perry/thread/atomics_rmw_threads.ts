// Atomics read-modify-write operations are atomic across `perry/thread`
// agents sharing one SharedArrayBuffer (Node's worker model differs, so this
// case's output is committed in tests/parity/expected/).
import { parallelMap, spawn } from "perry/thread";

const T = 8;
const N = 20000;
const ids = Array.from({ length: T }, (_, i) => i);

async function main() {
  const viaMap = new SharedArrayBuffer(64);
  parallelMap(ids, (_t: number) => {
    const a = new Int32Array(viaMap);
    for (let i = 0; i < 20000; i++) Atomics.add(a, 0, 1);
    return 0;
  });
  console.log("parallelMap add", new Int32Array(viaMap)[0]);

  const viaSpawn = new SharedArrayBuffer(64);
  await Promise.all(
    ids.map(() =>
      spawn(() => {
        const a = new Int32Array(viaSpawn);
        for (let i = 0; i < 20000; i++) Atomics.add(a, 0, 1);
        return 0;
      }),
    ),
  );
  console.log("spawn add", new Int32Array(viaSpawn)[0]);

  const narrow = new SharedArrayBuffer(64);
  await Promise.all(
    ids.map(() =>
      spawn(() => {
        const u8 = new Uint8Array(narrow, 3, 4);
        const big = new BigInt64Array(narrow, 16, 2);
        for (let i = 0; i < 20003; i++) {
          Atomics.add(u8, 1, 1);
          Atomics.sub(big, 1, 2n);
        }
        return 0;
      }),
    ),
  );
  console.log("u8 add", new Uint8Array(narrow)[4], "i64 sub", new BigInt64Array(narrow)[3]);

  // A compareExchange spin lock guarding a plain, non-atomic counter.
  const lockBuf = new SharedArrayBuffer(64);
  await Promise.all(
    ids.map(() =>
      spawn(() => {
        const lock = new Int32Array(lockBuf, 0, 1);
        const counter = new Int32Array(lockBuf, 8, 1);
        for (let i = 0; i < 5000; i++) {
          while (Atomics.compareExchange(lock, 0, 0, 1) !== 0) {}
          counter[0] = counter[0] + 1;
          Atomics.store(lock, 0, 0);
        }
        return 0;
      }),
    ),
  );
  console.log("cas lock counter", new Int32Array(lockBuf)[2], "lock", new Int32Array(lockBuf)[0]);

  // The same with exchange as the acquire.
  const xchgBuf = new SharedArrayBuffer(64);
  await Promise.all(
    ids.map(() =>
      spawn(() => {
        const lock = new Int32Array(xchgBuf, 0, 1);
        const counter = new Int32Array(xchgBuf, 8, 1);
        for (let i = 0; i < 5000; i++) {
          while (Atomics.exchange(lock, 0, 1) !== 0) {}
          counter[0] = counter[0] + 1;
          Atomics.store(lock, 0, 0);
        }
        return 0;
      }),
    ),
  );
  console.log("exchange lock counter", new Int32Array(xchgBuf)[2]);
}
main();
