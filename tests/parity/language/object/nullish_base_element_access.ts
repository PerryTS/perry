// Element reads and writes on a `null` / `undefined` base throw a TypeError
// (ToObject inside GetValue / PutValue) in node's wording, after the key and,
// for a write, the value were evaluated. An object key is not converted.
function attempt(label: string, f: () => unknown): void {
  try {
    f();
    console.log(label, "no throw");
  } catch (e) {
    console.log(label, (e as Error).constructor.name, (e as Error).message);
  }
}
const bases: any[] = [undefined, null];
const keys: any[] = [0, 1.5, -0, 1e21, NaN, "", "ab", true, null, undefined, 10n, Symbol("x"), Symbol()];
for (const b of bases) {
  for (const k of keys) {
    attempt(`get ${String(b)}[${String(k)}]`, () => b[k]);
    attempt(`set ${String(b)}[${String(k)}]`, () => {
      b[k] = 1;
    });
  }
  const objKey = {
    toString() {
      console.log("toString ran");
      return "k";
    },
  };
  attempt(`get ${String(b)}[object]`, () => b[objKey]);
  attempt(`set ${String(b)}[object]`, () => {
    b[objKey] = 1;
  });
  attempt(`order ${String(b)}`, () => {
    b[(console.log("key evaluated"), 3)] = (console.log("value evaluated"), 4);
  });
  attempt(`update ${String(b)}`, () => b[2]++);
  attempt(`compound ${String(b)}`, () => {
    b[2] += (console.log("rhs evaluated"), 1);
  });
}
console.log("end");
