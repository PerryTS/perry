// A 'data' listener added and removed beside a 'readable' one takes no chunk away from read().
import { Readable } from "node:stream";
const wait = (ms = 30) => new Promise((ok) => setTimeout(ok, ms));
const L = console.log;
async function* g(n = 6) {
  for (let i = 0; i < n; i++) yield "c" + i;
}
for (const mk of [
  () => Readable.from(g()),
  () =>
    new Readable({
      read() {
        (this as any).i = ((this as any).i ?? 0) + 1;
        this.push((this as any).i > 6 ? null : "r" + (this as any).i);
      },
    }),
])
  for (const mode of ["rd-first", "data-first", "off-late", "sync"]) {
    const r: any = mk();
    const got: string[] = [];
    const d = (c: any) => got.push("d" + c);
    const rd = () => {
      let c;
      while ((c = r.read()) !== null) got.push(String(c));
    };
    if (mode === "rd-first") {
      r.on("readable", rd);
      r.on("data", d);
      r.off("data", d);
    } else if (mode === "data-first") {
      r.on("data", d);
      r.on("readable", rd);
      r.off("data", d);
    } else if (mode === "off-late") {
      r.on("readable", rd);
      r.on("data", d);
      setImmediate(() => r.off("data", d));
    } else {
      r.on("data", d);
      r.off("data", d);
      r.on("readable", rd);
    }
    r.on("end", () => got.push("end"));
    await wait();
    L("2a", mode, got.join());
  }
