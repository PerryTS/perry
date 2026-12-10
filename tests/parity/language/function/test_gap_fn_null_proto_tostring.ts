// `f.toString()` reads `toString` through f's [[Prototype]] chain. A function
// relinked to null, or to an object chain that does not reach
// Function.prototype, has no Function.prototype.toString: the call is a
// TypeError, as are call/apply/bind. A chain that reaches Object.prototype
// answers with Object.prototype.toString, and a method on the chain wins.
function t(label: string, fn: () => unknown): void {
  try {
    console.log(label, String(fn()));
  } catch (e) {
    console.log(label, e instanceof TypeError ? "TypeError" : "other");
  }
}
function plain(a: number, b: number) { return a + b; }
const arrow = (x: number) => x;
class Klass {}
async function asy() {}
const bound = plain.bind(null);
const kinds: [string, any][] = [
  ["plain", plain], ["arrow", arrow], ["class", Klass], ["async", asy], ["bound", bound],
];
// Untouched: the source text.
for (const [name, f] of kinds) {
  t(name + " before", () => typeof f.toString());
}
for (const [name, f] of kinds) {
  Object.setPrototypeOf(f, null);
  t(name + " toString", () => f.toString());
  t(name + " typeof toString", () => typeof f.toString);
  t(name + " call", () => f.call(null));
  t(name + " apply", () => f.apply(null, []));
  t(name + " bind", () => f.bind(null));
  t(name + " String", () => String(f));
  t(name + " template", () => `${f}`);
  t(name + " concat", () => "" + f);
  t(name + " computed", () => f["toString"]());
}
// The function itself still runs.
t("plain runs", () => plain(1, 2));
// Relinked to an empty object: Object.prototype.toString.
function toObj() {}
Object.setPrototypeOf(toObj, {});
t("to {} toString", () => (toObj as any).toString());
t("to {} String", () => String(toObj));
// Relinked to an object with no prototype.
function toBare() {}
Object.setPrototypeOf(toBare, Object.create(null));
t("to bare toString", () => (toBare as any).toString());
t("to bare call", () => (toBare as any).call(null));
t("to bare String", () => String(toBare));
// Relinked to an object that defines the method.
function toMine() {}
Object.setPrototypeOf(toMine, { toString() { return "mine"; } });
t("to mine toString", () => (toMine as any).toString());
t("to mine String", () => String(toMine));
// An own toString still runs on a null-prototype function.
function withOwn() {}
Object.setPrototypeOf(withOwn, null);
(withOwn as any).toString = () => "own";
t("own toString", () => (withOwn as any).toString());
t("own String", () => String(withOwn));
// A chain of functions that ends in null.
function head() {}
function tail() {}
Object.setPrototypeOf(tail, null);
Object.setPrototypeOf(head, tail);
t("chain toString", () => (head as any).toString());
t("chain call", () => (head as any).call(null));
// Relinked back to Function.prototype.
function back() { return 1; }
Object.setPrototypeOf(back, null);
Object.setPrototypeOf(back, Function.prototype);
t("back toString", () => back.toString());
t("back call", () => back.call(null));
// A derived class whose parent function was relinked to null.
class Base {}
class Derived extends Base {}
Object.setPrototypeOf(Base, null);
t("derived toString", () => (Derived as any).toString());
// A hot site: untouched and null-prototype receivers alternate.
function h1() {}
function h2() {}
Object.setPrototypeOf(h2, null);
let ok = 0;
let te = 0;
for (let i = 0; i < 2000; i++) {
  const f: any = i % 2 === 0 ? h1 : h2;
  try {
    if (typeof f.toString() === "string") ok++;
  } catch (e) {
    if (e instanceof TypeError) te++;
  }
}
console.log("hot", ok, te);
// A function relinked to each kind of prototype: the chain decides whether
// Function.prototype.toString is inherited.
let deep: any = Function.prototype;
for (let i = 0; i < 100; i++) deep = Object.create(deep);
let deepObject: any = Object.prototype;
for (let i = 0; i < 100; i++) deepObject = Object.create(deepObject);
let deepNull: any = null;
for (let i = 0; i < 100; i++) deepNull = Object.create(deepNull);
function other() { return 2; }
const relinks: [string, any][] = [
  ["Object.prototype", Object.prototype], ["{}", {}],
  ["own toString", { toString() { return "own!"; } }], ["function", other],
  ["proxy of Function.prototype", new Proxy(Function.prototype, {})],
  ["proxy of {}", new Proxy({}, {})],
  ["chain 100 to Function.prototype", deep], ["chain 100 to Object.prototype", deepObject],
  ["chain 100 to null", deepNull],
];
for (const [name, proto] of relinks) {
  function g() { return 1; }
  Object.setPrototypeOf(g, proto);
  t(name + " String", () => String(g));
  t(name + " template", () => `${g}`);
  t(name + " concat", () => (g as any) + "");
  t(name + " toString", () => (g as any).toString());
}
