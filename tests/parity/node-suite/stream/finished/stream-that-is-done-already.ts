// finished() of a stream that failed, closed or ended before the call.
import { Readable, Writable, Duplex, PassThrough, finished } from "node:stream";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const mk: any = {
 readable: () => new Readable({ read() {} }), writable: () => new Writable({ write(c, e, cb) { cb(); } }),
 duplex: () => new Duplex({ read() {}, write(c, e, cb) { cb(); } }), pass: () => new PassThrough(),
};
for (const k of Object.keys(mk)) for (const how of ["error", "plain", "done", "emitted"]) for (const o of [undefined, { readable: false }, { writable: false }, { error: false }, {readable:false,writable:false}]) {
 const s = mk[k](); let calls: string[] = [];
 s.on("error", () => {});
 if (how === "error") s.destroy(new Error("own")); else if (how === "plain") s.destroy(); else if (how==="done") { if (s.push && k !== "pass") s.push(null); if (s.write) s.end("x"); if (s.read) s.resume(); } else s.emit("error", new Error("em"));
 await wait(3);
 const cb = (error: any) => calls.push(error ? error.message : "ok");
 try { o ? finished(s, o as any, cb) : finished(s, cb); } catch (e: any) { calls.push("throws " + e.code); }
 calls.push("|"); await wait(4);
 console.log(k, how, JSON.stringify(o) ?? "-", calls.join(" ") );
}
for (const k of Object.keys(mk)) for (const how of ["error", "plain", "end"]) { const s = mk[k](); const calls: string[] = []; s.on("error", () => {});
 if (how === "error") s.destroy(new Error("own")); else if (how === "plain") s.destroy(); else { if (k !== "pass" && s.push) s.push(null); if (s.end) s.end(); if (s.resume) s.resume(); }
 finished(s, (e: any) => calls.push(e ? e.message : "ok")); await wait(4); console.log("right after", k, how, calls.join(" ")); }
{ const s = new PassThrough({ autoDestroy: false }); const calls: string[] = []; s.end("x"); s.resume(); await wait(3); finished(s, (e: any) => calls.push(e ? e.message : "ok")); await wait(4); console.log("autoDestroy false, ended", calls.join(" ") || "pending"); }
{ const s = new PassThrough({ autoDestroy: false }); const calls: string[] = []; finished(s, (e: any) => calls.push(e ? e.message : "ok")); s.end("x"); s.resume(); await wait(4); console.log("autoDestroy false, before end", calls.join(" ") || "pending"); }
