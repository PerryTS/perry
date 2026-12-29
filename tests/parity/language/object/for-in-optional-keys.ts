// for-in over objects of one program-wide layout whose keys are present or not,
// so a key's place in the list is not its storage slot. Keys are deleted, added,
// hidden and inherited while the loop runs.
const mk = (n: number, f: number) => { const F = ["id", "x", "role", "text", "7", "u", "s", "model", "3", "seq"]; const o: any = { kind: "k" + n }; for (let i = 0; i < f; i++) o[F[(i * 3 + n) % 10]] = i; return o; };
const walk = (o: any, f?: (k: string) => void) => { const r: string[] = []; for (const k in o) { r.push(k); f?.(k); } return r.join(); };
const all: any[] = []; for (let n = 0; n < 12; n++) all.push(mk(n, n % 7));
class O { a?: number; b?: number; c?: number; d?: number; constructor(m: number) { if (m & 1) this.a = 1; if (m & 2) this.b = 2; if (m & 4) this.c = 3; if (m & 8) this.d = 4; } get g() { return 1; } }
for (let m = 0; m < 16; m++) all.push(new O(m), { ...new O(m), z: m });
const lit = (m: number) => { const o: any = {}; if (m & 1) o.a = 1; if (m & 2) o.b = undefined; if (m & 4) o.c = null; if (m & 8) o.d = 4; return o; };
for (let m = 0; m < 16; m++) all.push(lit(m));
for (let r = 0; r < 3; r++) {
  for (const o of all) console.log(walk(o), "|", Object.keys(o).join(), "|", walk({ ...o }), "|", JSON.stringify(o));
  for (const src of all) { const ks = Object.keys(src); if (ks.length < 2) continue;
    const cp = () => { const c: any = src instanceof O ? Object.assign(new O(0), src) : { ...src }; return c; };
    let c = cp(); console.log("delete later", walk(c, (k) => { if (k === ks[0]) delete c[ks[ks.length - 1]]; }), Object.keys(c).join());
    c = cp(); console.log("delete next", walk(c, (k) => { if (k === ks[0]) delete c[ks[1]]; }), Object.keys(c).join());
    c = cp(); console.log("delete self", walk(c, (k) => { delete c[k]; }), Object.keys(c).length);
    c = cp(); console.log("delete re-add", walk(c, (k) => { if (k === ks[0]) { delete c[ks[1]]; c[ks[1]] = 1; } }), Object.keys(c).join());
    c = cp(); console.log("add", walk(c, (k) => { c["n" + k] = 1; }), Object.keys(c).join());
    c = cp(); console.log("hide", walk(c, (k) => { if (k === ks[0]) Object.defineProperty(c, ks[1], { enumerable: false }); }), Object.keys(c).join());
    c = cp(); Object.defineProperty(c, ks[1], { enumerable: false }); console.log("hidden", walk(c));
    c = cp(); Object.setPrototypeOf(c, { inherited: 1, [ks[0]]: 2 }); console.log("inherit", walk(c));
    c = cp(); Object.freeze(c); console.log("frozen", walk(c)); console.log("proxy", walk(new Proxy(cp(), {})), "create", walk(Object.create(cp())));
  }
}
let t = 0; for (let i = 0; i < 100000; i++) { const o = lit(i & 15); for (const k in o) t += k.length + (o[k] ?? 9); } console.log(t);
const gen = function* (o: any) { for (const k in o) yield k; }; const g = all[9]; const it = gen(g); console.log(it.next().value, it.next().value, [...it].join());

// the object itself changes in the loop, not a copy of it
const wide = (m: number) => { const o: any = {}; for (let i = 0; i < 20; i++) if (m >> i & 1) o["w" + i] = i; return o; };
const named = (m: number) => { const o: any = {}; if (m & 1) o.p0 = 0; if (m & 2) o.p1 = 1; if (m & 4) o.p2 = 2; if (m & 8) o.p3 = 3; if (m & 16) o.p4 = 4; if (m & 32) o.p5 = 5; if (m & 64) o.p6 = 6; if (m & 128) o.p7 = 7; if (m & 256) o.p8 = 8; if (m & 512) o.p9 = 9; return o; };
class Late { a?: any; b?: any; constructor(m: number) { if (m & 1) (this as any).x = 1; if (m & 2) (this as any).y = 2; if (m & 4) (this as any).z = 3; } }
const makers: ((m: number) => any)[] = [lit, (m) => new O(m), named, wide, (m) => new Late(m)];
for (const make of makers) for (const m of [15, 14, 13, 11, 7, 1023, 682, 341, 0xfffff, 0xaaaaa]) {
  const n = Object.keys(make(m)).length; const seen: string[] = [];
  seen.push(walk(make(m)));
  for (let at = 0; at < Math.min(n, 5); at++) {
    let o = make(m), ks = Object.keys(o), i = 0; const last = ks[ks.length - 1];
    seen.push(walk(o, () => { if (i++ === at) delete o[last]; }) + ">" + Object.keys(o).length);
    o = make(m); i = 0; seen.push(walk(o, (k) => { if (i++ === at) for (const q of ks) if (q !== k) delete o[q]; }) + ">" + Object.keys(o).join());
    o = make(m); i = 0; seen.push(walk(o, () => { if (i++ === at) { delete o[last]; o[last] = "again"; } }) + ">" + o[last]);
    o = make(m); i = 0; seen.push(walk(o, () => { if (i++ === at) { o.b = 5; o.p1 = 6; o.p2 = 7; } }) + ">" + Object.keys(o).length);
    o = make(m); i = 0; let sum = ""; for (const k in o) { if (i++ === at) { for (const q of ks) o[q] = "n" + q; } sum += o[k] + ";"; } seen.push(sum);
    o = make(m); i = 0; sum = ""; for (const k in o) { if (i++ === at) delete o[k]; sum += o[k] + ";"; } seen.push(sum);
    o = make(m); i = 0; for (const k in o) { if (i++ === at) Object.defineProperty(o, last, { get() { return "got"; }, enumerable: true, configurable: true }); sum += o[k] + ";"; } seen.push(sum);
  }
  console.log(m, seen.join(" | "));
}
let held = 0; const keep: any[] = [];
for (let r = 0; r < 3000; r++) { const o = named(r & 1023); for (const k in o) { keep.push({ k, v: o[k], pad: [r] }); held += o[k]; } if (keep.length > 5000) keep.length = 0; } console.log(held);
