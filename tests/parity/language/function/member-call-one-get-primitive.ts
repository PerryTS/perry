// As member-call-one-get.ts, for a primitive receiver: its member is found on the wrapper prototype.
const out: string[] = [];
const t = (n: string, f: any) => { let r; try { r = "= " + String(f()); } catch (e) { r = String(e); } console.log(n, "[" + out.splice(0).join() + "]", r); };
const def = (o: any, k: string, v: any) => Object.defineProperty(o, k, { configurable: true, get() { out.push("get"); return v; } });
const rows: any[] = [["number", 5, Number], ["string", "s", String], ["boolean", true, Boolean], ["symbol", Symbol.iterator, Symbol], ["bigint", 7n, BigInt], ["own symbol", Symbol("a"), Symbol]];
for (const [n, v, C] of rows) { def(C.prototype, "z", undefined); t(n + " undefined", () => v.z(1)); def(C.prototype, "z2", 5); t(n + " number", () => v.z2(1)); def(C.prototype, "z3", (x: any) => x + 1); t(n + " function", () => v.z3(1)); t(n + " optional", () => v.z?.(1)); C.prototype.z4 = undefined; t(n + " data undefined", () => v.z4(1)); C.prototype.z5 = 3; t(n + " data number", () => v.z5(1)); }
