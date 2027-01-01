// Clauses of a switch in generators and async functions: a `yield` or
// `await` in a clause, and a return completion sent into it.
class A { p = 1; }
class B { p = "two"; }
const n = process.argv.length;
const log: string[] = [];
function* gen(k: string): any {
  let r: any = new A();
  switch (k) {
    case "a": { const got = yield r.p; if (got === "stop") return "stopped"; r = new B(); }
    case "b": { yield r.p; break; }
    case "c": { try { yield "c1"; return "c-ret"; } finally { log.push("fin c"); yield "c-fin"; } }
    case "d": { yield* ["d1", "d2"]; return "d-ret"; }
    case "e": { for (;;) { const x = yield "e"; if (x) return x; } }
    default: { throw new Error("default " + k); }
  }
  return r.p;
}
function drain(it: any, send: any[]): string {
  const out: string[] = [];
  try {
    for (let i = 0; i < 8; i++) { const s = it.next(send[i]); out.push(String(s.value) + (s.done ? "!" : "")); if (s.done) break; }
  } catch (e: any) { out.push("threw " + e.message); }
  return out.join(",");
}
for (const k of ["a", "b", "c", "d", "z"]) console.log("gen", k, drain(gen(k), []));
console.log("gen a stop", drain(gen("a"), [0, "stop"]));
console.log("gen e", drain(gen("e"), [0, 0, 0, "end"]));
{ const it = gen("c"); it.next(); console.log("return", JSON.stringify(it.return("r")), JSON.stringify(it.next()), log.join()); }

async function wait(v: any) { return v; }
async function af(k: string): Promise<any> {
  let r: any = null;
  switch (k) {
    case "a": { r = await wait(new A()); if (n < 0) return "never"; }
    case "b": { r = r === null ? await wait(new B()) : r; break; }
    case "c": { try { return await wait(new A()); } finally { log.push("af c"); await wait(0); } }
    case "d": { try { await Promise.reject(new B()); return "no"; } catch (e) { return e; } }
    case "e": { return await wait(new B()); }
    default: { throw new Error("af " + k); }
  }
  return r;
}
async function* ag(k: string): any {
  switch (k) {
    case "a": { yield await wait(1); }
    case "b": { yield 2; return 3; }
    default: { yield 4; }
  }
}
(async () => {
  for (const k of ["a", "b", "c", "d", "e", "z"]) try { console.log("af", k, (await af(k)).p); } catch (e: any) { console.log("af", k, e.message); }
  for (const k of ["a", "b", "z"]) { const out: any[] = []; for await (const v of ag(k)) out.push(v); console.log("ag", k, out.join()); }
  console.log(log.join("|"));
})();
