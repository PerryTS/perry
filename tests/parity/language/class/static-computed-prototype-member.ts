// `static ["prototype"]` is not an early error (only the non-computed name
// is), but defining it at class evaluation throws a TypeError: the class
// constructor's own `prototype` is non-configurable. A literal computed key
// must throw like an evaluated one, in every member form (test262
// language/statements/class/static-method-non-configurable-err and siblings).
const kinds: Array<[string, () => unknown]> = [
  ["field", () => class { static ["prototype"] = 1; }],
  ["method", () => class { static ["prototype"]() {} }],
  ["generator", () => class { static *["prototype"]() {} }],
  ["async method", () => class { static async ["prototype"]() {} }],
  ["getter", () => class { static get ["prototype"]() { return 1; } }],
  ["setter", () => class { static set ["prototype"](_v: unknown) {} }],
  ["evaluated key", () => { const k = "proto" + "type"; return class { static [k]() {} }; }],
];
for (const [kind, define] of kinds) {
  try {
    define();
    console.log(kind, "defined");
  } catch (e) {
    console.log(kind, (e as Error).constructor.name);
  }
}
// An instance member of that name is an ordinary prototype method.
class D { ["prototype"]() { return "instance"; } }
console.log(new D().prototype());
