// A question on a closed interface or with an aborted signal rejects; a second one leaves the first waiting.
import * as rlp from "node:readline/promises";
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
const io = () => {
  const i: any = new PassThrough();
  let _o = "";
  const o: any = new Writable({
    write(c, e, cb) {
      _o += c;
      cb();
    },
  });
  return { i, o, out: () => JSON.stringify(_o) };
};
await T("p question", async () => {
  const { i, o, out } = io();
  const r = rlp.createInterface({ input: i, output: o }) as any;
  const p = r.question("q?");
  i.write("yes\n");
  return (await p) + out();
});
await T("p question2", async () => {
  const { i, o, out } = io();
  const r = rlp.createInterface({ input: i, output: o }) as any;
  const p = r.question("q?");
  const q = r.question("r?");
  i.write("yes\nno\n");
  return Promise.race([Promise.all([p, q]), wait(50).then(() => "pending" + out())]);
});
await T("p question closed", async () => {
  const { i, o, out } = io();
  const r = rlp.createInterface({ input: i, output: o }) as any;
  r.close();
  return r.question("q");
});
await T("p question close pending", async () => {
  const { i, o, out } = io();
  const r = rlp.createInterface({ input: i, output: o }) as any;
  const p = r.question("q");
  r.close();
  return p;
});
await T("p sig", async () => {
  const { i, o, out } = io();
  const r = rlp.createInterface({ input: i, output: o }) as any;
  return r.question("q", { signal: AbortSignal.abort() });
});
await T("p sig2", async () => {
  const { i, o, out } = io();
  const r = rlp.createInterface({ input: i, output: o }) as any;
  const ac = new AbortController();
  const p = r.question("q", { signal: ac.signal });
  ac.abort();
  return p;
});
L("done");
