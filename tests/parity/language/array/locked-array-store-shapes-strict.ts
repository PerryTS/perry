"use strict";
// Every `a[int] = v` shape against a frozen, sealed and non-extensible array with a
// hole (strict code): a store that would add an element is refused.
const locks: [string, any][] = [["none", (x: any) => x], ["freeze", Object.freeze], ["seal", Object.seal], ["noext", Object.preventExtensions]];
function t(name: string, mk: () => any[], f: (a: any[]) => void) {
  for (const [l, lock] of locks) { const a = mk(); lock(a); let r = "ok"; try { f(a); } catch (e) { r = (e as Error).name; }
    let s = ""; for (let i = 0; i < a.length; i++) s += (i in a ? String(a[i]) : "hole") + ","; console.log(name, l, r, s); }
}
const holeA = () => [1, 2, , 4] as any[]; const holeO = () => [{}, 2, , 4] as any[]; const holeN = () => { const a: any[] = new Array(4); a[0] = 1.5; a[1] = 2.5; return a; };
function pI(a: any[], k: number, x: number) { a[k | 0] = x; }
function pD(a: any[], k: number, x: number) { a[k] = x * 0.5; }
function pS(a: any[], k: number, x: any) { a[k | 0] = x; }
function pC(a: any[], x: number) { a[2] = x; }
function pN(a: number[], k: number, x: number) { a[k | 0] = x; }
function lp(a: any[], x: number) { for (let i = 0; i < a.length; i++) a[i] = x; }
function lpn(a: number[], n: number) { for (let i = 0; i < n; i++) a[i] = i * 0.5; }
function rmw(a: any[], k: number) { a[k | 0] += 1; }
function inc(a: any[], k: number) { a[k | 0]++; }
function dw(a: any[]) { let i = a.length; while (i-- > 0) a[i] = i; }
for (const [n, m] of [["A", holeA], ["O", holeO], ["N", holeN]] as [string, () => any[]][]) {
  t("pI" + n, m, (a) => { pI(a, 1, 5); pI(a, 2, 5); }); t("pD" + n, m, (a) => { pD(a, 1, 5); pD(a, 2, 5); });
  t("pS" + n, m, (a) => { pS(a, 1, "s"); pS(a, 2, "s"); }); t("pC" + n, m, (a) => pC(a, 5)); t("pN" + n, m, (a) => { pN(a, 1, 5); pN(a, 2, 5); });
  t("lp" + n, m, (a) => lp(a, 5)); t("lpn" + n, m, (a) => lpn(a, 4)); t("rmw" + n, m, (a) => rmw(a, 2)); t("inc" + n, m, (a) => inc(a, 2)); t("dw" + n, m, dw);
  t("past" + n, m, (a) => pI(a, 4, 5));
}
