// An own method that is null (or another non-callable value) on a function
// value: the call reads it, and calling it throws a TypeError. Every function
// kind, cold and through a hot site.
function t(label: string, fn: () => unknown): void {
  try {
    console.log(label, String(fn()));
  } catch (e) {
    console.log(label, e instanceof TypeError ? "TypeError" : "other");
  }
}
function plain() {}
const arrow = () => 1;
class Klass {}
function* gen() {}
async function asy() {}
const bound = plain.bind(null);
const kinds: [string, any][] = [
  ["plain", plain], ["arrow", arrow], ["class", Klass], ["gen", gen], ["async", asy], ["bound", bound],
];
for (const [name, f] of kinds) {
  f.hasOwnProperty = null;
  f.custom = null;
  f.five = 5;
  t(name + " hasOwnProperty=null", () => f.hasOwnProperty("x"));
  t(name + " custom=null", () => f.custom());
  t(name + " five", () => f.five());
  t(name + " computed", () => f["has" + "OwnProperty"]("x"));
  t(name + " own read", () => f.hasOwnProperty === null);
}
// A sibling function keeps the inherited method.
function sibling() {}
const s: any = sibling;
t("sibling", () => s.hasOwnProperty("length"));
// Hot site: the receiver changes from untouched to nulled.
function a() {}
function b() {}
(b as any).hasOwnProperty = null;
let ok = 0;
let te = 0;
for (let i = 0; i < 2000; i++) {
  const f: any = i % 2 === 0 ? a : b;
  try {
    if (f.hasOwnProperty("name")) ok++;
  } catch (e) {
    if (e instanceof TypeError) te++;
  }
}
console.log("hot", ok, te);
// A restored own function wins again.
(b as any).hasOwnProperty = function (k: string) { return "own " + k; };
t("restored", () => (b as any).hasOwnProperty("q"));
// Plain objects for contrast.
const o: any = { hasOwnProperty: null };
t("object", () => o.hasOwnProperty("x"));
