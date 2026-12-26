// Each cursor function calls back once in every accepted form, also without a stream or a move.
import * as rl from "node:readline";
import { PassThrough, Writable } from "node:stream";
const L = console.log;
const wait = (ms = 20) => new Promise((ok) => setTimeout(ok, ms));
const er = (e: any) => e?.code ?? e?.message ?? "ok";
const T = (n: string, f: () => any) => {
  let p;
  try {
    p = Promise.resolve(f());
  } catch (e) {
    p = Promise.reject(e);
  }
  return Promise.race([p, new Promise((o) => setTimeout(() => o("NEVER"), 300))]).then(
    (v) => L(n, v),
    (e) => L(n, "ERR", e?.name, er(e), e?.message),
  );
};
for (const [n, f] of Object.entries<any>({
  clearLine: (s: any, cb: any) => rl.clearLine(s, 0, cb),
  clearLine1: (s: any, cb: any) => rl.clearLine(s, 1, cb),
  clearLinem: (s: any, cb: any) => rl.clearLine(s, -1, cb),
  cursorTo: (s: any, cb: any) => (rl as any).cursorTo(s, 3, cb),
  cursorTo2: (s: any, cb: any) => rl.cursorTo(s, 3, 4, cb),
  cursorTo3: (s: any, cb: any) => (rl as any).cursorTo(s, 3, undefined, cb),
  moveCursor: (s: any, cb: any) => rl.moveCursor(s, 1, -2, cb),
  move0: (s: any, cb: any) => rl.moveCursor(s, 0, 0, cb),
  clearScreenDown: (s: any, cb: any) => rl.clearScreenDown(s, cb),
  nullstream: (s: any, cb: any) => rl.clearLine(null as any, 0, cb),
  nan: (s: any, cb: any) => (rl as any).cursorTo(s, NaN, cb),
  stry: (s: any, cb: any) => (rl as any).cursorTo(s, "a", cb),
  xnull: (s: any, cb: any) => (rl as any).cursorTo(null, 1, cb),
  nully: (s: any, cb: any) => rl.clearScreenDown(null as any, cb),
  movenull: (s: any, cb: any) => rl.moveCursor(null as any, 1, 1, cb),
}))
  await T(
    n,
    () =>
      new Promise((ok) => {
        let out = "";
        const s = new Writable({
          highWaterMark: 4,
          write(c, e, cb) {
            out += c;
            cb();
          },
        });
        let sync = true;
        const ret = f(s, (...a: any[]) => ok(JSON.stringify(out) + ret2 + sync + JSON.stringify(a)));
        const ret2 = ret;
        sync = false;
      }),
  );
await T("badcb", () => (rl as any).clearLine(new PassThrough(), 0, 5));
await T("badcb2", () => (rl as any).cursorTo(new PassThrough(), 0, 5, "x"));
await T("nocb", () => rl.clearLine(new PassThrough(), 0));
L("done");
