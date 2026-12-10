// A function whose [[Prototype]] is null inherits nothing: reading an
// Object.prototype or Function.prototype method gives undefined and calling it
// throws a TypeError. Relinking to another object reads that object's chain.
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
async function asy() {}
const bound = plain.bind(null);
const kinds: [string, any][] = [
  ["plain", plain], ["arrow", arrow], ["class", Klass], ["async", asy], ["bound", bound],
];
for (const [name, f] of kinds) {
  Object.setPrototypeOf(f, null);
  t(name + " typeof", () => typeof f.hasOwnProperty);
  t(name + " hasOwnProperty", () => f.hasOwnProperty("name"));
  t(name + " propertyIsEnumerable", () => f.propertyIsEnumerable("name"));
  t(name + " isPrototypeOf", () => f.isPrototypeOf({}));
  t(name + " custom", () => f.custom());
  t(name + " call", () => f.call(null));
  t(name + " own still", () => Object.prototype.hasOwnProperty.call(f, "name"));
}
// An own method on a null-prototype function still runs.
function withOwn() {}
Object.setPrototypeOf(withOwn, null);
(withOwn as any).hasOwnProperty = (k: string) => "own " + k;
t("own method", () => (withOwn as any).hasOwnProperty("z"));
// Relinked to a plain object: Object.prototype's methods come back.
function toObj() {}
Object.setPrototypeOf(toObj, {});
t("to {} hasOwnProperty", () => (toObj as any).hasOwnProperty("name"));
t("to {} call", () => (toObj as any).call(null));
// Relinked to an object that defines the method.
function toMine() {}
Object.setPrototypeOf(toMine, { hasOwnProperty(k: string) { return "proto " + k; } });
t("to mine", () => (toMine as any).hasOwnProperty("y"));
// Relinked back to Function.prototype.
function back() {}
Object.setPrototypeOf(back, null);
Object.setPrototypeOf(back, Function.prototype);
t("back", () => (back as any).hasOwnProperty("name"));
// A derived class whose parent was relinked to null.
class Base {}
class Derived extends Base {}
Object.setPrototypeOf(Base, null);
t("derived of null base", () => (Derived as any).hasOwnProperty("name"));
// Hot site: untouched and null-prototype receivers alternate.
function h1() {}
function h2() {}
Object.setPrototypeOf(h2, null);
let ok = 0;
let te = 0;
for (let i = 0; i < 2000; i++) {
  const f: any = i % 2 === 0 ? h1 : h2;
  try {
    if (f.hasOwnProperty("name")) ok++;
  } catch (e) {
    if (e instanceof TypeError) te++;
  }
}
console.log("hot", ok, te);
