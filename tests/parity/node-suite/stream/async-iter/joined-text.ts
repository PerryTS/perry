// A loop over a stream with an encoding gets what is buffered as one string.
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
import { Readable, PassThrough, Writable } from "node:stream";
import { setImmediate as si } from "node:timers/promises";
const er = (e: any) => (e ? `${e.name}:${e.code}:${e.message}` : String(e));
const t = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "THROWS", er(e)); } };
function gen(log: string[]) { let i = 0; return { [Symbol.asyncIterator]() { return this; }, async next() { return { value: "v" + i, done: i++ > 5 }; }, async return() { log.push("return"); return { done: true, value: undefined }; } }; }
(async () => {
  for (const encoding of [undefined, "utf8", "hex", "base64"]) { const r = new Readable({ encoding: encoding as any, read() {} }); r.push("ab"); r.push("cd"); r.push("é"); const got: any[] = []; setImmediate(() => { r.push("ef"); r.push("gh"); setImmediate(() => { r.push("ij"); r.push(null); }); }); for await (const x of r) got.push(typeof x === "string" ? x : "b" + x.toString("latin1")); console.log("joined", encoding, JSON.stringify(got)); }
  { const r = new Readable({ read() {} }); r.setEncoding("utf8"); r.push("ab"); r.push("cd"); r.push(null); const got: any[] = []; for await (const x of r) got.push(x); console.log("joined2", got); }
  { const p = new PassThrough({ encoding: "utf8" }); p.write("ab"); p.write("cd"); p.end("ef"); const got: any[] = []; for await (const x of p) got.push(x); console.log("joined pt", got); }
  { const r = Readable.from(["ab", "cd"], { objectMode: false, encoding: "utf8" } as any); const got: any[] = []; for await (const x of r) got.push(x); console.log("joined from", got); }
  const slow = new Readable({ encoding: "utf8", highWaterMark: 4, read() { if (n++ < 6) setTimeout(() => { this.push("ab"); this.push("cd"); }, 1); else this.push(null); } }); let n = 0; const got: string[] = []; for await (const c of slow) got.push(c); console.log("slow", got.join());
  const e1 = new Readable({ encoding: "utf8", read() {} }); e1.push("ab"); setTimeout(() => e1.destroy(new Error("boom")), 5); try { for await (const c of e1) console.log("got", c); } catch (e) { console.log("err", er(e)); }
  const two = new Readable({ encoding: "utf8", read() {} }); const it = two[Symbol.asyncIterator](); const all = [it.next(), it.next(), it.next()]; two.push("x"); await wait(5); two.push("y"); two.push("z"); two.push(null); console.log((await Promise.all(all)).map((x) => `${x.value} ${x.done}`).join());
  const src = new Readable({ encoding: "utf8", read() {} }); const seen: string[] = []; src.on("data", (x) => seen.push(x)); src.push("a"); src.push("b"); setTimeout(() => { src.push("c"); src.push("d"); src.push(null); }, 3); const g2: string[] = []; for await (const x of src) g2.push(x); console.log("both", seen.join(), g2.join());
})();
