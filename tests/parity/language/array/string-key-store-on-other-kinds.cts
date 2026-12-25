// A sloppy store with a string or an unknown key through a binding declared as
// an array, or of no type, where the value is of another kind.
const log: string[] = [];
Object.defineProperty(String.prototype, "note", {
  set(v: any) {
    log.push(`${typeof this} ${String(this)} ${typeof v}`);
  },
  configurable: true,
});
Object.defineProperty(String.prototype, "40", {
  set(v: any) {
    log.push(`40 ${String(this)} ${typeof v}`);
  },
  configurable: true,
});
const values: [string, any][] = [
  ["string", "a longer string " + String(1)],
  ["true", JSON.parse("true")],
  ["bigint", BigInt("12345678901234567890")],
  ["object", { own: 1 }],
  ["array", [1, 2, 3]],
];
const text = (v: any) => (typeof v === "object" ? JSON.stringify(v) + Object.keys(v) : typeof v + " " + String(v));

// The key is a string, the receiver declared as an array.
function named(v: any, k: string, x: any) {
  const a: any[] = v;
  const result = (a[k as any] = x);
  return `${result === x} ${text(a)}`;
}
// Nothing is known of the receiver; a missing element is stored.
function untyped(v: any, k: any, x: any) {
  v[k] ??= x;
  return text(v);
}
// The same through a binding declared as a string.
function declared(v: string, k: any, x: any) {
  (v as any)[k] ??= x;
  return text(v);
}
const show = (name: string, f: () => string) => {
  log.length = 0;
  let line;
  try {
    line = f();
  } catch (e: any) {
    line = e.name;
  }
  console.log(name, line, log.join(";"));
};
for (const [name, value] of values) {
  for (const key of ["0", "note", "40", "x"]) {
    for (const x of [7, "text", { a: 1 }]) {
      show(`${name} ${key} ${typeof x}`, () => named(value, key, x));
    }
  }
  for (const key of ["note", "x", 40, 1.5]) {
    show(`${name} untyped ${key}`, () => untyped(value, key, { a: 1 }));
    show(`${name} untyped number ${key}`, () => untyped(value, key, 7));
    show(`${name} declared ${key}`, () => declared(value, key, { a: 1 }));
    show(`${name} declared number ${key}`, () => declared(value, key, 7));
  }
}
