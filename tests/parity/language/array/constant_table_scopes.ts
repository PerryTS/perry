// declaration order, resumed bodies, unusual scopes
const T = (n: string, f: () => any) => { let r; try { const v = f(); r = Array.isArray(v) ? JSON.stringify(v) : String(v); } catch (e) { r = (e as Error).name; } console.log(n, r); };
function early() { return e1[0][1]; }
T("table before its declaration", early);
const e1 = [[1, 2], [3, 4]];
T("table after its declaration", early);
const s1 = [[1, 2], [3, 4]];
T("row in a skipped case", () => { const f = (k: number) => { switch (k) { case 0: const r = s1[1]; return r[0]; case 1: return r[1]; } }; return [f(0), (() => { try { return f(1); } catch (e) { return (e as Error).name; } })()]; });
const s2 = [[1, 2], [3, 4]];
T("row read in its own scope first", () => { const out: any[] = []; for (let i = 0; i < 2; i++) { try { out.push(r[0]); } catch (e) { out.push((e as Error).name); } const r = s2[i]; out.push(r[1]); } return out; });
const g1 = [[1, 2], [3, 4]];
function* gen() { const r = g1[1]; yield r[0]; yield r[1]; for (let i = 0; i < 2; i++) { const q = g1[i]; yield q[0]; yield q[1]; } }
T("generator", () => [...gen()]);
const g2 = [[1, 2], [3, 4]];
async function as() { const r = g2[1]; await null; const x = r[0]; await null; let s = 0; for (let i = 0; i < 2; i++) { const q = g2[i]; await null; s = s * 10 + q[1]; for (let j = 0; j < 2; j++) { await null; s = s * 10 + g2[i][j]; } } return [x, r[1], s].join(); }
as().then((v) => console.log("async", v));
const v1 = [[1, 2], [3, 4]];
T("var without a value", () => { const f = (b: boolean) => { if (b) { var i = 1; } return v1[i as number][0]; }; return [f(true), (() => { try { return f(false); } catch (e) { return (e as Error).name; } })()]; });
T("var column without a value", () => { const f = (b: boolean) => { if (b) { var i = 1; } return String(v1[0][i as number]); }; return [f(true), f(false)]; });
const c1 = [[1, 2, 3], [4, 5, 6]];
T("counter after the loop", () => { let j = 0; const o: any[] = []; for (j = 0; j < 3; j++) o.push(c1[0][j]); o.push(String(c1[0][j])); return o; });
const c2 = [[1, 2, 3], [4, 5, 6]];
T("counter in a closure", () => { const fs: any[] = []; for (let j = 0; j < 3; j++) fs.push(() => c2[1][j]); return fs.map((f) => f()); });
const c3 = [[1, 2, 3], [4, 5, 6]];
T("var counter in a closure", () => { const fs: any[] = []; for (var j = 0; j < 3; j++) fs.push(() => String(c3[1][j])); return fs.map((f) => f()); });
const c4 = [[1, 2, 3], [4, 5, 6]];
T("counter moved in the body", () => { const o: any[] = []; for (let j = 0; j < 3; j++) { j++; o.push(String(c4[0][j])); } return o; });
const c6 = [[1, 2, 3], [4, 5, 6]];
T("counter down", () => { const o: any[] = []; for (let j = 2; j >= 0; j--) o.push(c6[1][j]); for (let j = 3; j > 0; j--) o.push(c6[1][j - 1]); return o; });
const c7 = [[1, 2, 3], [4, 5, 6]];
T("counter by the row length", () => { const o: any[] = []; for (let i = 0; i < c7.length; i++) for (let j = 0; j <= c7[i].length; j++) o.push(String(c7[i][j])); return o; });
const c8 = [[1, 2, 3], [4, 5, 6]];
T("fraction start", () => { const o: any[] = []; for (let j = 0.5; j < 3; j++) o.push(String(c8[0][j])); return o; });
const K = 2; const K2 = K + 1;
const k1 = [[1, 2, 3], [4, 5, 6]];
T("const keys", () => [k1[K - 1][K], String(k1[0][K2]), k1[K2 - 2][K2 % 2]]);
const b1 = [[1, 2, 3], [4, 5, 6]];
T("bigint keys", () => { const n: any = 5n; return [b1[(n & 1n) as any][(n & 2n) as any], b1[1][(n >> 2n) as any]]; });
const x1 = [[1, 2], [3, 4]];
T("for of and spread", () => { let s = 0; for (const r of x1) for (const v of r) s += v; return [s, Math.max(...x1[1])]; });
const x2 = [[1, 2], [3, 4]];
T("in, length, json", () => [1 in x2[0], x2[0].length, JSON.stringify(x2)]);
const x3 = [[1, 2], [3, 4]];
class L { static #p = x3[1][0]; #q() { return x3[0][1]; } static r = () => String(x3[1][2]); go() { return [L.#p, this.#q(), L.r()]; } [`m${x3[0][0]}`]() { return x3[1][1]; } }
T("class", () => [...new L().go(), (new L() as any).m1()]);
const x4 = [[1, 2], [3, 4]];
T("object members", () => { const o = { get a() { return x4[1][1]; }, b(i = x4[0][1]) { return i; }, [x4[0][0]]: x4[1][0] }; return [o.a, o.b(), (o as any)[1]]; });
const x5 = [[1, 2], [3, 4]];
T("compound", () => { x5[0][0] += 5; x5[1][1]--; (x5[0] as any)[1] ||= 7; return JSON.stringify(x5); });
const x6 = [[1, 2], [3, 4]];
T("call on an element", () => [x6[0][1].toFixed(1), (x6[1][0] as any)?.toString(), `${x6[1][1]}`]);
{ const y1 = [[1, 2], [3, 4]]; T("block table", () => [String(y1[1][2]), y1[1][1]]); }
function inner(i: number) { const z = [[1, 2], [3, 4]]; z[0][0] = i; return [z[0][0], String(z[1][2])]; }
T("local table", () => [...inner(5), ...inner(6)]);
T;
let u1 = [[1, 2], [3, 4]]; T("let table", () => { u1 = [[9]] as any; return [u1[0][0], String(u1[0][1])]; });
var u2 = [[1, 2], [3, 4]]; var u2 = [[8, 7], [6, 5]]; T("var table twice", () => [u2[0][0], u2[1][1]]);
const m1 = [[0x7fffffff, 1], [-1, 0]];
T("arithmetic", () => { let s = 0; for (let i = 0; i < 2; i++) for (let j = 0; j < 2; j++) s = (s * 31 + m1[i][j]) | 0; return [s, m1[0][0] + m1[0][1], m1[0][0] * m1[0][0], m1[1][0] >>> 0]; });
// Every way to reach a read of a row without its declaration having run just before it.
const E = (f: () => any) => { try { return String(f()); } catch (e) { return (e as Error).name; } };
const w1 = [[1, 2], [3, 4], [5, 6]];
T("fall through a case", () => [2, 1, 0].map((k) => E(() => { switch (k) { case 0: const r = w1[1]; case 1: return r[1]; default: const q = w1[2]; return q[0]; } })));
const w2 = [[1, 2], [3, 4], [5, 6]];
function* g3(k: number) { const r = w2[2]; try { yield r[0]; const q = w2[1]; yield q[1]; if (k) throw new Error("x"); yield q[0]; } catch (e) { yield r[1]; const z = w2[1]; yield z[0]; } finally { yield r[0]; } while (k-- > 0) { const p = w2[1]; yield p[0]; if (k === 1) continue; yield p[1]; } }
T("generator with try and loops", () => [[...g3(0)], [...g3(3)]]);
const w3 = [[1, 2], [3, 4], [5, 6]];
async function a3(k: number) { const o: any[] = []; const r = w3[2]; for (let i = 0; i < 3; i++) { const q = w3[i]; await null; o.push(q[1], r[0]); try { await null; if (i === k) throw 1; o.push(q[0]); } catch { await null; o.push(-q[1]); } finally { await null; o.push(r[1]); } } return o.join(); }
a3(1).then((v) => console.log("async with try and a loop", v)); a3(9).then((v) => console.log("async without a throw", v));
const w4 = [[1, 2], [3, 4], [5, 6]];
async function* ag() { const r = w4[2]; yield r[0]; await null; yield r[1]; for (const k of [0, 1]) { const q = w4[1]; yield q[k & 1]; await null; yield q[1]; } }
(async () => { const o: any[] = []; for await (const v of ag()) o.push(v); console.log("async generator", o.join()); })();
const w5 = [[1, 2], [3, 4], [5, 6]];
T("try, catch, finally", () => [0, 1, 2].map((k) => { const o: any[] = []; const f = () => { if (k === 1) throw 1; return 0; }; try { f(); const r = w5[1]; o.push(r[0]); if (k === 2) throw 2; o.push(r[1]); } catch (e) { const r = w5[2]; o.push(r[0]); } finally { const r = w5[0]; o.push(r[1]); } return o; }));
const w6 = [[1, 2], [3, 4], [5, 6]];
T("labels", () => { const o: any[] = []; outer: for (let i = 0; i < 3; i++) { for (let j = 0; j < 2; j++) { if (i === 1) continue outer; const r = w6[i]; if (j === 1 && i === 2) break outer; o.push(r[j]); } const q = w6[i]; o.push(q[1]); } skip: { if (o.length > 0) break skip; const r = w6[1]; o.push(r[0]); } return o; });
const w7 = [[1, 2], [3, 4], [5, 6]];
T("back edge before the declaration", () => { const o: any[] = []; let i = 0; while (i < 3) { if (i > 0) o.push(E(() => r[0])); if (i > 0) { try { o.push(r[1]); } catch (e) { o.push((e as Error).name); } } const r = w7[1]; i++; o.push(r[1]); } return o; });
const w8 = [[1, 2], [3, 4], [5, 6]];
T("closure", () => { const o: any[] = []; const early = () => r[0]; o.push(E(early)); const r = w8[1]; o.push(E(early)); const fs: any[] = []; for (let i = 0; i < 3; i++) { const q = w8[i]; fs.push(() => q[1]); } for (const f of fs) o.push(f()); return o; });
const w9 = [[1, 2], [3, 4], [5, 6]];
T("var row", () => [0, 1].map((k) => E(() => { if (k) { var r = w9[1]; } return r![1]; })));
const wa = [[1, 2], [3, 4], [5, 6]];
T("var row twice", () => { const o: any[] = []; for (let i = 0; i < 2; i++) { if (i) o.push(r![0]); var r = wa[2]; o.push(r[1]); } return o; });
const wb = [[1, 2], [3, 4], [5, 6]];
T("same name in two scopes", () => { const r = wb[0]; const o: any[] = [r[0]]; { const r = wb[1]; o.push(r[0]); } o.push(r[1]); if (o.length) { const r = wb[2]; o.push(r[1]); } return o; });
