// A test of a `var` against `undefined` before its declarator ran, or after a
// branch or loop that may have skipped it.
type N = number | undefined;
function c1(n: number): any { var w; let s = 0; for (let i = 0; i < n; i++) { s += w === undefined ? 0.5 : w; w = i; } return s; }
function c2(n: number): any { var w: any; let s = 0; for (let i = 0; i < n; i++) { s += w === undefined ? 0.5 : w; w = i * 0.5; } return s; }
function c3(n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += w === undefined ? 0.5 : w; var w = i; } return s; }
function c4(n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += w !== undefined ? w : 0.5; var w = i; } return s; }
function c5(n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += w == null ? 0.5 : w; var w = i; } return s; }
function c6(n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += typeof w === "undefined" ? 0.5 : w; var w = i; } return s; }
function c7(n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += w ?? 0.5; var w = i; } return s; }
function c8(n: number): any { let w: N; let s = 0; for (let i = 0; i < n; i++) { s += w === undefined ? 0.5 : w; w = i; } return s; }
function c9(n: number): any { let w: N = undefined; let s = 0; for (let i = 0; i < n; i++) { s += w ?? 0.5; w = i; } return s; }
function d1(c: boolean): any { let s = 0; if (c) { var w = 3; } s += w === undefined ? 0.5 : w; return s; }
function d2(c: boolean): any { let s = 0; if (c) { var w = 3; } return s + (w === undefined ? 0.5 : w); }
function d3(c: boolean): any { if (c) { var w = 3; } return w === undefined ? 0.5 : w; }
function d4(c: boolean): any { if (c) { var w = 3; } return w === undefined; }
function d5(c: boolean): any { if (c) { var w = 3; } return typeof w; }
function d6(c: boolean): any { if (c) { var w = 3; } return w ?? 0.5; }
function d7(c: boolean): any { if (c) { var w = 3; } return w == null ? 1 : 2; }
function d8(c: boolean): any { let s = 0; if (c) { var w = 3; } s += w == null ? 0.5 : w; return s; }
function d9(c: boolean): any { let s = 0; if (c) { var w = 3; } s += w !== undefined ? w : 0.5; return s; }
function e1(c: boolean): any { let s = 0; if (c) { var w = 3; } s += typeof w === "undefined" ? 0.5 : w; return s; }
function e2(c: boolean): any { let s = 0; if (c) { var w = 3; } s += w ?? 0.5; return s; }
function e3(c: boolean): any { let s = 0; if (c) { var w = 3; } s += w || 0.5; return s; }
function e4(c: boolean): any { let s = 0; if (c) { var w = 3; } s += w ? w : 0.5; return s; }
function e5(c: boolean): any { let s = 0; let w: N; if (c) w = 3; s += w === undefined ? 0.5 : w; return s; }
function e6(c: boolean): any { let s = 0; let w: N; if (c) w = 3; s += w ?? 0.5; return s; }
function e7(c: boolean): any { let s = 0; if (c) { var w = 3; } if (w === undefined) s += 0.5; else s += w; return s; }
function e8(c: boolean): any { let s = 0; if (c) { var w = 3; } s += w === undefined ? 0.5 : 1; return s; }
function e9(c: boolean): any { let s = 0; if (c) { var w = 3; } s += undefined === w ? 0.5 : w; return s; }
function g1(c: boolean): any { let s = 0; if (c) { var w = 3; } s -= w === undefined ? 0.5 : w; return s; }
function g2(c: boolean): any { let s = 1; if (c) { var w = 3; } s *= w === undefined ? 0.5 : w; return s; }
function g3(c: boolean): any { let s = 0; if (c) { var w = 3; } s |= w === undefined ? 8 : w; return s; }
function g4(c: boolean): any { let s = 0; if (c) { var w = 3; } const t = w === undefined ? 0.5 : w; s += t; return s; }
function g5(c: boolean): any { let s = 0; if (c) { var w = 3; } s = s + (w === void 0 ? 0.5 : w); return s; }
function g6(c: boolean): any { let s = 0; if (c) { var w = 3; } s += (w as any) === null ? 0.5 : 1; return s; }
function g7(c: boolean): any { let s = 0; if (c) { var w = 3; } s += w == undefined ? 0.5 : w; return s; }
function g8(c: boolean): any { let s = 0; if (c) { var w = 3; } s += w != null ? w : 0.5; return s; }
function g9(c: boolean): any { let s = 0; if (c) { var w = 3; } s += Number.isNaN(w as any) ? 0.5 : 1; return s; }
function h1(c: boolean): any { let s = 0; if (c) { var w = 3; } s += Math.max(w === undefined ? 0.5 : w, 0.25); return s; }
function h2(c: boolean): any { let s = 0; if (c) { var w = 3; } s += (w === undefined ? 0.5 : w) * 2; return s; }
function h3(c: boolean): any { let s = 0; if (c) { var w = 3.5; } s += w === undefined ? 0.5 : w; return s; }
function h4(c: boolean): any { let s = 0; for (let k = 0; k < 2; k++) { if (c) { var w = 3.5; } s += w === undefined ? 0.5 : w; } return s; }
function h5(c: boolean): any { let s = 0; if (c) { var w = 3; } s += (w === undefined && 0.5) || 1; return s; }
function h6(c: boolean): any { const a = new Float64Array(1); if (c) { var w = 3; } a[0] = w === undefined ? 0.5 : w; return a[0]; }
function h7(c: boolean): any { const a = [0]; if (c) { var w = 3; } a[0] = w === undefined ? 0.5 : w; return a[0]; }
function h8(c: boolean): any { if (c) { var w = 3; } return (w === undefined ? 0.5 : w) < 1; }
function h9(c: boolean): any { let s = 0; s += w === undefined ? 0.5 : w; var w = 3; s += w; return s; }
function m1(n: number): any { let s = 0; for (var j = 0; j < n; j++) { const v = j * 0.5; var w: number = v; } s += w === undefined ? 0.5 : w; return s; }
function m2(n: number): any { const a = new Uint32Array(8); a[2] = 7; let s = 0; for (var j = 0; j < n; j++) { var w = a[j]; s += w; } s += w === undefined ? 0.5 : w; return s; }
const T: [string, (x: any) => any, any[]][] = [
 ["c1",c1,[0,1,4]],["c2",c2,[0,1,4]],["c3",c3,[0,1,4]],["c4",c4,[0,1,4]],["c5",c5,[0,1,4]],["c6",c6,[0,1,4]],["c7",c7,[0,1,4]],["c8",c8,[0,1,4]],["c9",c9,[0,1,4]],
 ["m1",m1,[0,1,4]],["m2",m2,[0,1,4]],
];
for (const [k, f] of Object.entries({d1,d2,d3,d4,d5,d6,d7,d8,d9,e1,e2,e3,e4,e5,e6,e7,e8,e9,g1,g2,g3,g4,g5,g6,g7,g8,g9,h1,h2,h3,h4,h5,h6,h7,h8,h9})) T.push([k, f as any, [false, true]]);
for (const [k, f, xs] of T) console.log(k + " " + xs.map((x) => { try { return String(f(x)); } catch (e) { return (e as Error).name; } }).join(" "));
