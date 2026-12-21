// Runtime entries that take a call's arguments and run something that can
// collect before they read the last one: Date.UTC and new Date(y, m, ...)
// convert field after field, Reflect.construct with a Proxy newTarget runs a
// `prototype` get before the constructor replay, and new Error(msg, { cause })
// converts the message before it stores the cause; performance.mark and
// new PerformanceMark convert the name before they read the options, and
// performance.measure reads one option after another. Each conversion here
// allocates enough to collect, then writes the object read next, so a read
// from the object's old address is visible.
let sink = 0;
const CH = 12000;
function churn(): void { for (let i = 0; i < CH; i++) { const o = { a: i, b: [i, i + 1], c: "s" + i }; sink += o.b.length; } }
const n = (v: number): any => ({ pad: [v, v], valueOf() { churn(); return this.pad[1]; } });
const mk = (v: number): any => ({ v: v, pad: [v, v + 1] });
// The conversion collects, then writes the victim: a stale read misses the write.
const tm = (s: string, victim: any): any => ({ toString() { churn(); victim.v += 1000; return s; } });
const nv = (x: number, victim: any): any => ({ valueOf() { churn(); victim.v += 1000; return x; } });
const N = 3;
const row = (label: string, f: () => string): void => {
  const c = new Map<string, number>();
  for (let i = 0; i < N; i++) { let s: string; try { s = f(); } catch (e: any) { s = "threw " + e; } c.set(s, (c.get(s) || 0) + 1); }
  console.log(label + " => " + [...c].map(([k, v]) => k + " x" + v).join(" | "));
};

row("Date.UTC(n(2020), n(1), n(2), n(3), n(4), n(5), n(6))", () => String(Date.UTC(n(2020), n(1), n(2), n(3), n(4), n(5), n(6))));
row("Date.UTC(nv(2020, b), b, 3), b written by the year", () => { const b: any = { valueOf() { return this.v; }, v: 1 }; return String(Date.UTC(nv(2020, b), b, 3)); });
const plainLocal = new Date(2020, 1, 2, 3, 4, 5, 6).getTime();
row("new Date(n(2020), n(1), n(2), n(3), n(4), n(5), n(6))", () => String(new Date(n(2020), n(1), n(2), n(3), n(4), n(5), n(6)).getTime() === plainLocal));
const DC: any = Date;
row("new (Date as any)(n(2020), ..., n(6))", () => String(new DC(n(2020), n(1), n(2), n(3), n(4), n(5), n(6)).getTime() === plainLocal));
row("new Date(nv(2020, b), b), b written by the year", () => { const b: any = { valueOf() { return this.v; }, v: 1 }; const d = new Date(nv(2020, b), b); return String(d.getMonth() === new Date(2020, 1001).getMonth() && d.getFullYear() === new Date(2020, 1001).getFullYear()); });

function F() {}
const NT: any = new Proxy(F, { get(t: any, k: any, r: any) { churn(); return Reflect.get(t, k, r); } });
let VICTIM: any = null;
const NTW: any = new Proxy(F, { get(t: any, k: any, r: any) { churn(); if (VICTIM) { VICTIM.v += 1000; VICTIM = null; } return Reflect.get(t, k, r); } });
class K { x: any; y: any; constructor(x: any, y: any) { this.x = x; this.y = y; } }
const mkK = (): any => class { x: any; y: any; constructor(x: any, y: any) { this.x = x; this.y = y; } };
const KE = mkK();
const xy = (o: any): string => String(o.x.v) + "," + String(o.y.v) + "," + String(o.y.pad[1]) + "," + String(Object.getPrototypeOf(o) === F.prototype);
row("Reflect.construct(K, [a, b], Proxy newTarget)", () => xy(Reflect.construct(K, [mk(1), mk(2)], NT)));
row("Reflect.construct(K, [a, b], Proxy newTarget writing b)", () => { const b = mk(2); VICTIM = b; return xy(Reflect.construct(K, [mk(1), b], NTW)); });
row("Reflect.construct(class expression, [a, b], Proxy newTarget)", () => xy(Reflect.construct(KE, [mk(1), mk(2)], NT)));
row("Reflect.construct(class expression, [a, b], Proxy newTarget writing b)", () => { const b = mk(2); VICTIM = b; return xy(Reflect.construct(KE, [mk(1), b], NTW)); });

const ce = (e: any): string => e.message + "," + String(e.cause.v) + "," + String(e.cause.pad[1]);
row("new Error(tm('m', c), { cause: c })", () => { const c = mk(1); return ce(new Error(tm("m", c), { cause: c })); });
const EC: any = Error;
row("new (Error as any)(tm('m', c), { cause: c })", () => { const c = mk(1); return ce(new EC(tm("m", c), { cause: c })); });

const pm = (m: any): string => m.name + "," + String(m.detail.v) + "," + String(m.detail.pad[1]);
row("performance.mark(tm('pm', o.detail), o)", () => { const o = { detail: mk(1) }; return pm(performance.mark(tm("pm", o.detail), o)); });
row("new PerformanceMark(tm('pm', o.detail), o)", () => { const o = { detail: mk(1) }; return pm(new PerformanceMark(tm("pm", o.detail), o)); });
const PMC: any = (globalThis as any).PerformanceMark;
row("new (PerformanceMark as any)(tm('pm', o.detail), o)", () => { const o = { detail: mk(1) }; return pm(new PMC(tm("pm", o.detail), o)); });
// The first option read collects; every later one reads the options where they are now.
const gm = (key: string, extra: any): any => { const o: any = { ...extra, detail: mk(1) }; Object.defineProperty(o, key, { enumerable: true, get() { churn(); o.detail = mk(5); return 2; } }); return o; };
row("performance.measure('pe', { start: collecting getter, end, detail })", () => { const m: any = performance.measure("pe", gm("start", { end: 7 })); return pm(m) + "," + m.startTime + "," + m.duration; });
row("performance.measure('pd', { start, duration: collecting getter, detail })", () => { const m: any = performance.measure("pd", gm("duration", { start: 3 })); return pm(m) + "," + m.startTime + "," + m.duration; });
row("new PerformanceMark('ps', { startTime: collecting getter, detail })", () => { const m: any = new PerformanceMark("ps", gm("startTime", {})); return pm(m) + "," + m.startTime + "," + m.duration; });

// An allocation sits between these entries and their argument reads.
const P: any = new Proxy(function () {}, { apply(_t: any, _th: any, a: any[]) { return a; } });
const holder: any = { P };
row("Proxy callee through a value call", () => { const a = holder.P(mk(1), mk(2), mk(3)); return String(a[0].v + a[1].v + a[2].pad[1]); });
class S { static f(a: any, ...rest: any[]): any { return [a, rest]; } }
const SC: any = S;
row("static f(a, ...rest) through a class value", () => { const r = SC.f(mk(1), mk(2), mk(3)); return String(r[0].v + r[1][0].v + r[1][1].pad[1]); });
console.log("sink " + (sink > 0 ? "ok" : "0"));
