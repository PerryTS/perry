// Every listener method, 'pause' and 'resume', a second question, and use after close().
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
await T("once", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  let n = 0;
  r.once("line", (l: string) => {
    n++;
    ev.push("once" + l);
  });
  i.write("a\nb\n");
  await wait();
  i.end("c");
  await wait();
  return n + ev.join();
});
await T("once close", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  const g: string[] = [];
  r.once("close", () => g.push("c"));
  r.once("line", (l: string) => g.push(l));
  r.on("line", (l: string) => g.push("on" + l));
  i.end("a\nb\n");
  await wait();
  return g.join();
});
await T("off/prepend/removeAll/count", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  const g: string[] = [];
  const f = () => g.push("f");
  r.on("line", f);
  r.prependListener("line", () => g.push("p"));
  r.prependOnceListener("line", () => g.push("po"));
  i.write("a\n");
  await wait();
  r.off("line", f);
  i.write("b\n");
  await wait();
  g.push(String(r.listenerCount("line")));
  r.removeAllListeners("line");
  i.write("c\n");
  await wait();
  return g.join();
});
await T("pause", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  ev.push(String(r.pause() === r));
  r.pause();
  ev.push("P" + i.isPaused());
  r.resume();
  r.resume();
  i.write("x\n");
  await wait();
  r.close();
  r.close();
  await wait();
  return ev.join();
});
await T("pause2", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  i.write("1\n2\n3\n");
  r.on("line", (l: string) => {
    if (l === "1") r.pause();
  });
  await wait();
  ev.push("|");
  r.resume();
  await wait();
  i.end();
  await wait();
  return ev.join();
});
await T("pause closed", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  r.close();
  r.pause();
  return 1;
});
await T("resume closed", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  r.close();
  r.resume();
  return 1;
});
await T("write", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  r.pause();
  r.write("hey\n");
  await wait();
  return ev.join();
});
await T("write closed", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  r.close();
  r.write("hey\n");
  return 1;
});
await T("prompt closed", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  r.close();
  r.prompt();
  return 1;
});
await T("prompt paused", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  r.pause();
  r.prompt();
  r.setPrompt("$ ");
  r.prompt();
  return ev.join() + out() + r.getPrompt();
});
await T("question2", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  const g: string[] = [];
  r.question("q1?", (a: string) => g.push("a1" + a));
  r.question("q2?", (a: string) => g.push("a2" + a));
  i.write("one\ntwo\n");
  await wait();
  return g.join() + "|" + ev.join() + out();
});
await T("question nest", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  const g: string[] = [];
  r.question("q1?", (a: string) => {
    g.push("a1" + a);
    r.question("q2?", (b: string) => g.push("a2" + b));
  });
  i.write("one\ntwo\nthree\n");
  await wait();
  return g.join() + "|" + ev.join() + out();
});
await T("question closed", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  r.close();
  r.question("x", () => {});
  return 1;
});
await T("question sig", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  const ac = new AbortController();
  const g: string[] = [];
  r.question("x", { signal: ac.signal }, (a: string) => g.push(a));
  ac.abort();
  i.write("l\n");
  await wait();
  r.question("x", { signal: ac.signal }, (a: string) => g.push(a));
  i.write("m\n");
  await wait();
  return g.join() + "|" + ev.join();
});
await T("question nocb", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  r.question("x");
  i.write("l\n");
  await wait();
  return ev.join() + out();
});
await T("question paused", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  r.pause();
  r.question("x", (a: string) => ev.push("A" + a));
  i.write("l\n");
  await wait();
  return ev.join();
});
await T("close pending q", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  r.question("x", (a: string) => ev.push("A" + a));
  r.close();
  await wait();
  return ev.join();
});
await T("iter", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  i.end("a\nb\nc");
  const oo: string[] = [];
  for await (const l of r) oo.push(l as string);
  return oo.join();
});
await T("iter ev", async () => {
  const { i, o, out } = io();
  const r = rl.createInterface({ input: i, output: o, terminal: false });
  const ev: string[] = [];
  r.on("line", (x: any) => ev.push("line" + x));
  r.on("pause", () => ev.push("pause"));
  r.on("resume", () => ev.push("resume"));
  r.on("close", () => ev.push("close"));
  i.end("a\nb\nc");
  for await (const l of r) {
    break;
  }
  await wait();
  return ev.join();
});
L("done");
