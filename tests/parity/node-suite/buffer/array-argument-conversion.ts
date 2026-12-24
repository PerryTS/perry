// An array whose elements are converted to numbers by a built-in, where a
// conversion collects or changes the array: which elements are read, and when.
const show = (n: string, f: () => any) => { let r; try { r = JSON.stringify(f()); } catch (e: any) { r = e.name + ": " + e.message; } console.log(n, r.length > 200 ? r.slice(0, 160) + "#" + r.length : r); };
const churn = () => { let m: any[] = []; for (let r = 0; r < 2; r++) { m = []; for (let i = 0; i < 20000; i++) m.push({ i, s: "k" + i }); } return m.length; };
type Act = (a: any[]) => void;
const acts: Record<string, Act> = {
  none: () => {}, collect: () => { churn(); }, grow: (a) => { for (let i = 0; i < 200; i++) a.push(i); churn(); }, zero: (a) => { a.length = 0; churn(); }, two: (a) => { a.length = 2; },
  store: (a) => { a[5] = 77; a[6] = "88"; churn(); }, shift: (a) => { a.shift(); }, getter: (a) => { Object.defineProperty(a, 5, { get() { churn(); return 55; }, configurable: true }); },
};
const val = (run: () => void, v: any): any => ({ valueOf() { run(); return v; } });
const mk = (act: Act, at = 1): any[] => { const a: any[] = []; for (let i = 0; i < 12; i++) a.push(i + 1); let n = 0; a[at] = val(() => { if (!n++) act(a); }, 9); return a; };
const uses: Record<string, (a: any) => any> = {
  "new Uint8Array": (a) => Array.from(new Uint8Array(a)), "Uint8Array.from": (a) => Array.from(Uint8Array.from(a)), "Buffer.from": (a) => Array.from(Buffer.from(a)), "new Float64Array": (a) => Array.from(new Float64Array(a)),
  "max spread": (a) => Math.max(...a), "min spread": (a) => Math.min(...a), "max apply": (a) => Math.max.apply(null, a), "min apply": (a) => Math.min.apply(null, a), "max mixed": (a) => Math.max(3, ...a),
};
for (const [u, f] of Object.entries(uses)) {
  for (const [k, act] of Object.entries(acts)) { show(`${u} | ${k}`, () => f(mk(act))); show(`${u} | ${k} late`, () => f(mk(act, 7))); }
  show(`${u} | getter grows`, () => { const a: any[] = [1, 2, 3, 4]; let n = 0; Object.defineProperty(a, 1, { get() { if (!n++) { for (let i = 0; i < 40; i++) a.push(200 + (i % 9)); churn(); } return 6; } }); return f(a); });
  show(`${u} | strings`, () => f(["3", "12", "7"])); show(`${u} | hole`, () => f([1, , 3])); show(`${u} | empty`, () => f([])); show(`${u} | nan`, () => String(f([1, NaN, 3]))); show(`${u} | bigint`, () => f([1, 2n, 3])); show(`${u} | symbol`, () => f([1, Symbol("s"), 3]));
  show(`${u} | big`, () => { const b: any[] = []; for (let i = 0; i < 5000; i++) b.push(i % 251); b[17] = val(churn, 5); return f(b); });
  show(`${u} | own iterator`, () => { const a: any = [1, 2, 3]; a[Symbol.iterator] = function* () { yield 8; yield 9; }; return f(a); });
}
show("order", () => { const o: string[] = []; const a: any[] = [val(() => o.push("c0"), 1), 0, val(() => o.push("c2"), 3)]; Object.defineProperty(a, 1, { get() { o.push("g1"); return val(() => o.push("c1"), 2); } }); new Uint8Array(a); o.push("|"); Buffer.from(a); o.push("|"); Math.max(...a); o.push("|"); Math.min.apply(null, a); return o; });
show("-0", () => [Object.is(Math.max(...[-0, 0]), 0), Object.is(Math.min(...[0, -0]), -0)]);
