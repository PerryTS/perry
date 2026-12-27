// A loop that is left destroys its stream with an AbortError, once.
import { Readable, PassThrough, Writable } from "node:stream";
import { setImmediate as si } from "node:timers/promises";
const er = (e: any) => (e ? `${e.name}:${e.code}:${e.message}` : String(e));
const t = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "THROWS", er(e)); } };
function gen(log: string[]) { let i = 0; return { [Symbol.asyncIterator]() { return this; }, async next() { return { value: "v" + i, done: i++ > 5 }; }, async return() { log.push("return"); return { done: true, value: undefined }; } }; }
(async () => {
  { const log: string[] = []; const r = Readable.from(gen(log) as any); r.on("error", (e) => log.push("error " + er(e))); r.on("close", () => log.push("close")); for await (const x of r) { log.push(x); break; } await si(); await si(); console.log("break", log.join(" ; "), r.destroyed, er(r.errored)); }
  { const log: string[] = []; const r = Readable.from(["a", "b", "c"]); r.on("error", (e) => log.push("error " + er(e))); r.on("close", () => log.push("close")); const it = r[Symbol.asyncIterator](); await it.next(); await it.return!(); await si(); await si(); console.log("return", log.join(" ; "), r.destroyed, er(r.errored), r.readableAborted); }
  { const log: string[] = []; const r = Readable.from(["a", "b", "c"]); r.on("error", (e) => log.push("error " + er(e))); r.on("close", () => log.push("close")); try { for await (const x of r) { throw new Error("mine"); } } catch (e) { log.push("caught " + er(e)); } await si(); await si(); console.log("throw", log.join(" ; "), er(r.errored)); }
  { const log: string[] = []; const r = new Readable({ read() { this.push("x"); } }); r.on("error", (e) => log.push("error " + er(e))); r.on("close", () => log.push("close")); for await (const x of r) break; await si(); await si(); console.log("readable break", log.join(" ; "), r.destroyed, er(r.errored), r.readableAborted); }
  { const log: string[] = []; const r = new PassThrough(); r.write("x"); r.on("error", (e) => log.push("error " + er(e))); r.on("close", () => log.push("close")); for await (const x of r) break; await si(); await si(); console.log("pt break", log.join(" ; "), r.destroyed, er(r.errored)); }
  { const r = Readable.from(["a", "b"]); for await (const x of r.iterator({ destroyOnReturn: false })) break; await si(); console.log("no destroy", r.destroyed); }
  { const log: string[] = []; const r = Readable.from(["a", "b"]); for await (const x of r); await si(); console.log("full", r.destroyed, er(r.errored), log.join()); }
  { const log: string[] = []; const w = (Readable as any).toWeb(Readable.from(gen(log) as any)); const rd = w.getReader(); await rd.read(); await rd.cancel("why"); await si(); await si(); console.log("web cancel", log.join(" ; ")); }
  { const log: string[] = []; const src = gen(log); const r = Readable.from(src as any); r.on("error", (e) => log.push("E " + er(e))); r.destroy(); await si(); await si(); console.log("destroy", log.join(" ; ")); }
  { const log: string[] = []; const r = Readable.from(gen(log) as any); r.on("error", (e) => log.push("E " + er(e))); await (r as any)[Symbol.asyncDispose](); await si(); console.log("dispose", log.join(" ; ")); }
})();
