// An index store through a binding declared as an array, where the value is of
// another kind: a primitive takes no property, and the binding keeps its value.
const values: [string, any][] = [
  ["true", JSON.parse("true")],
  ["bigint", BigInt("5")],
  ["string", "a longer string " + String(1)],
  ["object", {}],
  ["date", new Date(0)],
  ["array", [1, 2, 3]],
];
const text = (v: any) => (v instanceof Date ? "date" : typeof v === "object" ? JSON.stringify(v) : typeof v + " " + String(v));

function numbers(v: any, k: any) {
  let a: number[] = v;
  try {
    a[k] = 7;
  } catch (e: any) {
    return `${e.name}, ${text(a)}`;
  }
  return text(a);
}
function fraction(v: any, k: number) {
  let a: number[] = v;
  try {
    a[k * 0.5] = 7;
  } catch (e: any) {
    return `${e.name}, ${text(a)}`;
  }
  return text(a);
}
function strings(v: any, k: any) {
  let a: string[] = v;
  try {
    a[k] = "s" + k;
  } catch (e: any) {
    return `${e.name}, ${text(a)}`;
  }
  return text(a);
}
function objects(v: any, k: any) {
  let a: object[] = v;
  try {
    a[k] = { k };
  } catch (e: any) {
    return `${e.name}, ${text(a)}`;
  }
  return text(a);
}
class Strict {
  static numbers(v: any, k: any) {
    let a: number[] = v;
    try {
      a[k] = 7;
    } catch (e: any) {
      return `${e.name}, ${text(a)}`;
    }
    return text(a);
  }
  static objects(v: any, k: any) {
    let a: object[] = v;
    try {
      a[k] = { k };
    } catch (e: any) {
      return `${e.name}, ${text(a)}`;
    }
    return text(a);
  }
}
const show = (name: string, f: () => string) => console.log(name, f());
for (const [name, value] of values) {
  for (const key of [0, 1, "2", "x"]) {
    show(`${name} numbers ${key}`, () => numbers(value, key));
    show(`${name} strings ${key}`, () => strings(value, key));
    show(`${name} objects ${key}`, () => objects(value, key));
    show(`${name} strict numbers ${key}`, () => Strict.numbers(value, key));
    show(`${name} strict objects ${key}`, () => Strict.objects(value, key));
  }
  show(`${name} fraction`, () => fraction(value, 2));
}
