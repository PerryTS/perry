// The order of hooks, callbacks and events, with each hook slow or failing.
import { Writable, finished } from "node:stream";
const L: string[] = [];
const log = (...a: any[]) => {
  L.push(
    a
      .map((x) =>
        x instanceof Error ? ((x as any).code ?? x.message) : typeof x === "string" ? x : JSON.stringify(x),
      )
      .join(" "),
  );
};
const wait = (ms = 15) => new Promise((ok) => setTimeout(ok, ms));
const watch = (n: string, s: any) => {
  for (const e of ["finish", "end", "close", "error", "drain", "prefinish"])
    s.on(e, (x: any) => log(n, e, x ?? ""));
  return s;
};
const mk = (n: string, o: any = {}) =>
  watch(
    n,
    new Writable({
      highWaterMark: 8,
      write(c, e, cb) {
        log(n, "write", String(c));
        o.slow ? setTimeout(cb, 3) : o.failAt === String(c) ? cb(new Error("bad " + c)) : cb();
      },
      final(cb) {
        log(n, "final");
        o.finalErr ? cb(new Error("final")) : o.finalSlow ? setTimeout(cb, 3) : cb();
      },
      destroy(e, cb) {
        log(n, "_destroy", e?.message ?? "null");
        o.destroySlow ? setTimeout(() => cb(e), 3) : cb(e);
      },
      ...o.opts,
    }),
  );
const acts: Record<string, (w: any, n: string) => void> = {
  end: (w, n) => w.end("x", (e: any) => log(n, "endcb", e?.code ?? e?.message ?? "ok")),
  end2: (w, n) => {
    w.end((e: any) => log(n, "e1", e?.code ?? "ok"));
    w.end((e: any) => log(n, "e2", e?.code ?? "ok"));
  },
  endafter: (w, n) => {
    w.end("q");
    w.on("finish", () => w.end((e: any) => log(n, "late", e?.code ?? "ok")));
  },
  writeend: (w, n) => {
    w.end("a");
    w.write("b", (e: any) => log(n, "wcb", e?.code ?? "ok"));
  },
  destroy: (w, n) => {
    w.write("a", (e: any) => log(n, "wa", e?.code ?? "ok"));
    w.write("b", (e: any) => log(n, "wb", e?.code ?? "ok"));
    w.destroy();
  },
  destroyerr: (w, n) => {
    w.write("a", (e: any) => log(n, "wa", e?.code ?? e?.message ?? "ok"));
    w.end((e: any) => log(n, "ecb", e?.code ?? e?.message ?? "ok"));
    w.destroy(new Error("why"));
  },
  cork: (w, n) => {
    w.cork();
    w.write("1");
    w.write("2");
    w.end("3", () => log(n, "corkend"));
  },
  empty: (w, n) => {
    w.write("");
    w.write("z");
    w.end("", (e: any) => log(n, "endempty", e?.code ?? "ok"));
  },
};
for (const [o, v] of Object.entries({
  plain: {},
  slow: { slow: 1 },
  finalErr: { finalErr: 1 },
  finalSlow: { finalSlow: 1 },
  destroySlow: { destroySlow: 1 },
  noAuto: { opts: { autoDestroy: false } },
  noEmit: { opts: { emitClose: false } },
  fail: { failAt: "a" },
}))
  for (const [a, f] of Object.entries(acts)) {
    const n = o + "/" + a;
    const w = mk(n, v);
    finished(w, (e) => log(n, "finished", e ?? "ok"));
    try {
      f(w, n);
    } catch (e: any) {
      log(n, "throw", e);
    }
    await wait();
    log(
      n,
      w.destroyed,
      w.writableFinished,
      w.writableEnded,
      w.writable,
      w.errored?.message ?? null,
      w.closed,
    );
  }
console.log(L.join("\n"));
