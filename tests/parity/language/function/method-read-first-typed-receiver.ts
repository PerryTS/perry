// A method of a receiver with a known type is read before the arguments of its call.
const show = (n: string, f: () => any) => { try { console.log(n, String(f())); } catch (e: any) { console.log(n, e.name); } };
const old = (): any => "old"; const neu = (): any => "new";
// typed receivers
show("arr map", () => { const a = [1, 2]; (a as any).map = old; return a.map(((a as any).map = neu, (v) => v)); });
show("arr map f", () => { const a = [1, 2]; (a as any).map = old; const f = () => { (a as any).map = neu; return (v: any) => v; }; return a.map(f()); });
show("arr indexOf f", () => { const a = [1, 2]; (a as any).indexOf = old; const f = () => { (a as any).indexOf = neu; return 1; }; return a.indexOf(f()); });
show("arr push two", () => { const a = [1, 2]; (a as any).push = old; const f = () => { (a as any).push = neu; return 1; }; return a.push(f(), 2); });
show("arr unshift", () => { const a = [1, 2]; (a as any).unshift = old; const f = () => { (a as any).unshift = neu; return 1; }; return a.unshift(f()); });
show("arr splice", () => { const a = [1, 2]; (a as any).splice = old; const f = () => { (a as any).splice = neu; return 1; }; return a.splice(f()); });
show("arr sort", () => { const a = [1, 2]; (a as any).sort = old; const f = () => { (a as any).sort = neu; return (x: number, y: number) => x - y; }; return a.sort(f()); });
show("arr with", () => { const a = [1, 2]; (a as any).with = old; const f = () => { (a as any).with = neu; return 1; }; return a.with(f(), 1); });
show("arr tolocale", () => { const a = [1, 2]; (a as any).toLocaleString = old; const f = () => { (a as any).toLocaleString = neu; return "en"; }; return a.toLocaleString(f()); });
show("arr fill", () => { const a = [1, 2]; (a as any).fill = old; const f = () => { (a as any).fill = neu; return 1; }; return a.fill(f()); });
show("map get", () => { const a = new Map([[1, 2]]); (a as any).get = old; const f = () => { (a as any).get = neu; return 1; }; return a.get(f()); });
show("map set", () => { const a = new Map([[1, 2]]); (a as any).set = old; const f = () => { (a as any).set = neu; return 1; }; return a.set(f(), 2); });
show("map set late", () => { const a = new Map([[1, 2]]); const f = () => { (a as any).set = neu; return 1; }; return a.set(f(), 2).size; });
show("set has", () => { const a = new Set([1, 2]); (a as any).has = old; const f = () => { (a as any).has = neu; return 1; }; return a.has(f()); });
show("set has proto", () => { const a = new Set([1, 2]); const f = () => { Object.setPrototypeOf(a, { has: neu }); return 1; }; return a.has(f()); });
show("date setTime", () => { const a = new Date(0); (a as any).setTime = old; const f = () => { (a as any).setTime = neu; return 1; }; return a.setTime(f()); });
show("ta fill", () => { const a = new Uint8Array(2); (a as any).fill = old; const f = () => { (a as any).fill = neu; return 1; }; return a.fill(f()); });
show("ta copyWithin", () => { const a = new Uint8Array(2); (a as any).copyWithin = old; const f = () => { (a as any).copyWithin = neu; return 1; }; return a.copyWithin(f(), 0); });
show("ta copyWithin late", () => { const a = new Uint8Array(2); const f = () => { (a as any).copyWithin = neu; return 1; }; return a.copyWithin(f(), 0); });
show("ta push", () => { const a = new Uint8Array(2); (a as any).push = old; const f = () => { (a as any).push = neu; return 1; }; return (a as any).push(f()); });
show("ta push late", () => { const a = new Uint8Array(2); const f = () => { (a as any).push = neu; return 1; }; return (a as any).push(f()); });
show("re test", () => { const a = /1/; (a as any).test = old; const f = () => { (a as any).test = neu; return "1"; }; return a.test(f()); });
show("dv", () => { const a = new DataView(new ArrayBuffer(4)); (a as any).getInt8 = old; const f = () => { (a as any).getInt8 = neu; return 1; }; return a.getInt8(f()); });
show("num", () => { const n = 255; const f = () => 16; return n.toString(f()); });
// getters in the argument
const g = (x: any, m: string, v: any) => ({ get p() { x[m] = neu; return v; } });
show("g arr slice", () => { const a: any = [1]; a.slice = old; return a.slice(g(a, "slice", 0).p); });
const t1: any = [1]; t1.indexOf = old; const g1 = g(t1, "indexOf", 0); show("g arr indexOf", () => t1.indexOf(g1.p));
const t3: any = new DataView(new ArrayBuffer(4)); t3.getInt8 = old; const g3 = g(t3, "getInt8", 0); show("g dv own", () => t3.getInt8(g3.p));
const t4: any = new DataView(new ArrayBuffer(4)); const g4 = g(t4, "getInt8", 0); show("g dv", () => t4.getInt8(g4.p));
const t5: any = new Date(0); t5.toString = old; const g5 = g(t5, "toString", 16); show("g toString", () => t5.toString(g5.p));
const t6: any = Buffer.from("a"); const g6 = g(t6, "toString", "hex"); show("g buf toString", () => t6.toString(g6.p));
const t7: any = { toString: old }; const g7 = g(t7, "toString", "hex"); show("g obj toString", () => t7.toString(g7.p));
const t8: any = new Map(); t8.get = old; const g8 = g(t8, "get", "hex"); show("g map", () => t8.get(g8.p));
const t9: any = new Uint8Array(2); t9.copyWithin = old; const g9 = g(t9, "copyWithin", 0); show("g ta", () => t9.copyWithin(g9.p, 0));
const dp = DataView.prototype as any, dorig = dp.getInt8;
show("dv proto", () => { const d = new DataView(new ArrayBuffer(4)); const f = () => { dp.getInt8 = neu; return 0; }; return d.getInt8(f()); });
show("dv proto2", () => { const d = new DataView(new ArrayBuffer(4)); const f = () => { dp.getInt8 = dorig; return 0; }; return d.getInt8(f()); });
show("dv proto any", () => { const d: any = new DataView(new ArrayBuffer(4)); const f = () => { dp.getInt8 = neu; return 0; }; return d["get" + "Int8"](f()); });
dp.getInt8 = dorig;
class S extends DataView { getInt8(_: number): any { return "sub"; } }
show("sub own", () => { const d = new S(new ArrayBuffer(4)); const f = () => { (d as any).getInt8 = neu; return 0; }; return d.getInt8(f()); });
show("sub proto", () => { const d = new S(new ArrayBuffer(4)); const f = () => { (S.prototype as any).getInt8 = neu; return 0; }; return d.getInt8(f()); });
class M extends Map<any, any> { get(_: any) { return "sub"; } }
show("subm own", () => { const d = new M(); const f = () => { (d as any).get = neu; return 0; }; return d.get(f()); });
class A2 extends Array<any> { indexOf(_: any): any { return "sub"; } }
show("suba own", () => { const d = new A2(); const f = () => { (d as any).indexOf = neu; return 0; }; return d.indexOf(f()); });
class U extends Uint8Array { fill(_: any): any { return "sub"; } }
show("subu own", () => { const d = new U(2); const f = () => { (d as any).fill = neu; return 0; }; return d.fill(f()); });
class D2 extends Date { setTime(_: any): any { return "sub"; } }
show("subd own", () => { const d = new D2(0); const f = () => { (d as any).setTime = neu; return 0; }; return d.setTime(f()); });
// spread
show("sp slice", () => { const a: any = [1]; a.slice = old; const f = () => { a.slice = neu; return [0]; }; return a.slice(...f()); });
show("sp map get", () => { const a: any = new Map([[0, 1]]); const f = () => { Object.setPrototypeOf(a, { get: neu }); return [0]; }; return a.get(...f()); });
// an argument that stores to the prototype itself
show("dv store", () => { const d = new DataView(new ArrayBuffer(4)); return d.getInt8((dp.getInt8 = neu, 0)); });
dp.getInt8 = dorig;
