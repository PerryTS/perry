// The rest of a string is an ordinary object: what programs do with it
// afterwards gives the same results as for one filled by hand.
import * as util from "node:util";

const src: any = "abcde".split("").join(""), long: any = "abcdefgh", wide: any = "a\u00e9\u{1f600}z\ud800";
const ways: Record<string, () => any> = {
  short: () => { const { ...r } = src; return r; },
  long: () => { const { ...r } = long; return r; },
  wide: () => { const { ...r } = wide; return r; },
  gaps: () => { const { 0: a, 3: b, ...r } = src; return r; },
};
const s = (v: any): string => { try { return JSON.stringify(v) + ""; } catch (e) { return (e as Error).name; } };
const desc = (o: any): string => Reflect.ownKeys(o).map((k) => { const d: any = Object.getOwnPropertyDescriptor(o, k); return String(k) + ":" + ("value" in d ? s(d.value) : "acc") + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : ""); }).join(",");
const uses: Record<string, (o: any) => any> = {
  plain: () => 0, name: (o) => { o.z = 1; o.a = 2; }, index: (o) => { o[20] = 1; o[9] = 2; o.b = 3; o[0] = "n"; }, far: (o) => { o[5000] = 1; o.q = 1; o[4] = "x"; }, farther: (o) => { o[3000000] = 1; }, top: (o) => { o[4294967294] = 1; o[4294967295] = 2; },
  del: (o) => [delete o[1], delete o[1], delete o[7], 1 in o], delAdd: (o) => { delete o[2]; o[2] = "back"; o.n = 1; delete o.n; o.n = 2; }, delAll: (o) => { for (const k of Object.keys(o)) delete o[k]; o.x = 1; o[1] = 2; },
  length: (o) => [o.length, "length" in o, (o.length = 3), Array.from(o)], getter: (o) => { Object.defineProperty(o, 1, { get: () => "G", enumerable: true, configurable: true }); return o[1]; }, readonly: (o) => { Object.defineProperty(o, "2", { value: "R", writable: false }); try { o[2] = 5; } catch (e) { return (e as Error).name; } },
  freeze: (o) => { Object.freeze(o); try { o[1] = 9; } catch (e) { return [(e as Error).name, Object.isFrozen(o)]; } }, seal: (o) => { Object.seal(o); try { o[1] = 9; delete o[2]; } catch (e) { return [(e as Error).name, Object.isSealed(o)]; } }, noext: (o) => { Object.preventExtensions(o); try { o[1] = 9; o[30] = 1; } catch (e) { return [(e as Error).name, Object.isExtensible(o)]; } },
  proto: (o) => { const c = Object.create(o); return [c[1], 1 in c, Object.keys(c), (() => { const r = []; for (const k in c) r.push(k); return r; })()]; }, setProto: (o) => { Object.setPrototypeOf(o, { 1: "p", 30: "q", n: 1 }); return [o[1], o[30], o.n]; }, setNull: (o) => { Object.setPrototypeOf(o, null); return [o[1], Object.keys(o)]; },
  forin: (o) => { const r = []; for (const k in o) { r.push(k); if (k === "1") delete o[2]; } return r; }, entries: (o) => [Object.entries(o), Object.values(o), Object.keys(o)], json: (o) => [JSON.stringify(o), JSON.stringify(o, null, 1), JSON.stringify([o]), JSON.stringify(o, ["1", "4"])], copies: (o) => [{ ...o }, Object.assign({ k: 1 }, o), structuredClone(o), Object.assign([], o)], rest: (o) => { const { 1: a, ...r } = o; r.k = 1; return [a, r]; },
  compare: (o) => [util.isDeepStrictEqual(o, { ...o }), util.isDeepStrictEqual(o, { ...src })], inspect: (o) => { o[2] = o[3] = "-"; delete o[5]; delete o[6]; return util.inspect(o); }, reads: (o) => [o[1], o["1"], o["01"], o[1.5], o[-1], o[-0], o["-0"], o[8], o?.[1], Object.hasOwn(o, 1), o.hasOwnProperty("4"), Reflect.has(o, 5), Reflect.get(o, "5"), o.propertyIsEnumerable(1)],
  reflect: (o) => [Reflect.set(o, 1, "s"), Reflect.set(o, "11", "t"), Reflect.defineProperty(o, "12", { value: 1 }), Reflect.deleteProperty(o, 12), Reflect.deleteProperty(o, 4)], symbol: (o) => { o[Symbol.iterator] = function* () { yield this[1]; }; return [...o]; }, arrayUse: (o) => [Array.prototype.map.call({ ...o, length: 8 }, (v: any) => v + "!"), Array.prototype.join.call(Object.assign(o, { length: 4 }), "-")], push: (o) => { o.length = 8; Array.prototype.push.call(o, "P"); Array.prototype.shift.call(o); return Array.prototype.reverse.call(o) === o; }, math: (o) => { o[1] += "+"; o[2]++; o[3] ??= "none"; o[40] ??= "new"; return [o[1], o[2]]; }, map: (o) => [new Map(Object.entries(o)).size, Object.fromEntries(Object.entries(o)), String(o), typeof o, o.constructor === Object, Object.prototype.toString.call(o)],
  many: (o) => { for (let i = 0; i < 2000; i++) o[i] = i; for (let i = 0; i < 2000; i += 3) delete o[i]; return Object.keys(o).length; }, names: (o) => { for (let i = 0; i < 100; i++) o["n" + i] = i; o[8] = "8"; return Object.keys(o).length; }, proxy: (o) => { const p: any = new Proxy(o, {}); p[1] = "P"; delete p[2]; return [Object.keys(p), { ...p }]; }, class: (o) => { class K { constructor(v: any) { return v; } } class L extends K { f = 1; constructor(v: any) { super(v); } } return new L(o) === o; },
};
for (const [w, make] of Object.entries(ways)) for (const [u, use] of Object.entries(uses)) {
  const o = make(); let r; try { r = use(o); } catch (e) { r = (e as Error).name; }
  console.log(w, u, "|", s(r), "|", desc(o));
}

// Names in the pattern that are, or only look like, an index.
const list = ["0", "00", "01", "1", "-0", "-1", "1.5", "1e0", " 1", "4", "5", "length", "4294967294", "4294967295", "4294967296", "99999999999999999999", "", "a"];
for (const t of [src, long, wide, "", "x"]) {
  for (const k of list) { const { [k]: v, ...r } = t; console.log(s(t), s(k), s(v), desc(r)); }
  for (const k of [0, 1, -0, 1.5, 4, 7, 4294967295, -1]) { const { [k]: v, ...r } = t; console.log(s(t), k, s(v), desc(r)); }
  { const { [Symbol.iterator]: v, [Symbol("x")]: w, ...r } = t; console.log(typeof v, w, desc(r)); }
  { const { 4: a, 1: b, 0: c, 2: d, 3: e, ...r } = t; console.log(s([a, b, c, d, e]), desc(r)); }
}

// A pattern that takes every unit, and long strings of both encodings.
const { 0: p0, 1: p1, ...none } = "ab" as any; none.x = 1; none[3] = 2; console.log(p0 + p1, desc(none));
for (const unit of ["q", "\u00e9", "\u4e00", "\u{1f600}", "\udc00"]) for (const n of [1023, 1024, 1025, 20000]) {
  const t = unit.repeat(n); const { 5: x, [n - 1]: y, ...r } = t as any; const keys = Object.keys(r); let same = 0;
  for (let i = 0; i < t.length; i++) if (r[i] === (i === 5 || i === n - 1 ? undefined : t[i])) same++;
  r.last = 1; r[n + 5000] = "far";
  console.log(s(unit), n, keys.length, keys[4], keys[5], keys[keys.length - 1], same === t.length, s([x, y]), Object.keys(r).slice(-2).join());
}

// Names taken from the end, then writes at, after and far past the end.
const steps = (name: string, o: any, writes: [any, any?][]): void => {
  const state = (step: string): void => {
    const seen: string[] = []; for (const k in o) seen.push(k + "=" + s(o[k]));
    console.log(name, step, Object.keys(o).join(), JSON.stringify(o), seen.join(), s(Object.values(o)), desc(o), 2 in o, s(o[2]));
  };
  state("made");
  for (const [key, ...value] of writes) { if (value.length) { o[key] = value[0]; state(String(key) + " set"); } else state(String(key) + " deleted " + delete o[key]); }
};
const byHand = (t: string, taken: number[]): any => { const o: any = JSON.parse("{}"); for (let i = 0; i < t.length; i++) o[i] = t[i]; for (const i of taken) delete o[i]; return o; };
const lists: [any, any?][][] = [[[2, 1], [3, 1], [1]], [[3, 1], [2, 1], [3], [2]], [[2000, 1], [1, "b"], [2, "c"], [2000], [0]], [[5000, 1], [2, 1], [1]], [[1], [0], [0, "a"], ["n", 1], [2, 1]]];
for (const t of ["abc", "ab\u00e9", "\u4e00\u{1f600}"] as any[]) lists.forEach((writes, i) => {
  { const { 2: c, ...r } = t; steps(s(t) + " last " + i, r, writes); }
  { const { 1: b, 2: c, ...r } = t; steps(s(t) + " after first " + i, r, writes); }
  { const { 0: a, 1: b, 2: c, ...r } = t; steps(s(t) + " all " + i, r, writes); }
  steps(s(t) + " by hand last " + i, byHand(t, [2]), writes); steps(s(t) + " by hand after first " + i, byHand(t, [2, 1]), writes); steps(s(t) + " by hand other order " + i, byHand(t, [1, 2]), writes);
});
