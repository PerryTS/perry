// A built-in static called through parentheses or a TS-only wrapper calls that built-in.
const show = (name: string, f: () => any) => {
  try { console.log(name, f()); } catch (e: any) { console.log(name, "threw", e.message); }
};
show("no argument", () => (Array.isArray as any)());
show("as", () => (Array.isArray as any)([]));
show("parentheses", () => (Array.isArray)([]));
show("non-null", () => Array.isArray!([]));
show("satisfies", () => (Array.isArray satisfies any)([]));
show("two wrappers", () => ((Array.isArray as any)!)({}));
show("computed", () => (Math["min"] as any)(4, 3));
show("Math.max", () => (Math.max as any)(1, 2));
show("Math.floor", () => (Math.floor as any)(2.7));
show("Array.of", () => (Array.of as any)(1, 2).length);
show("Array.from", () => (Array.from as any)("ab").length);
show("JSON.stringify", () => (JSON.stringify as any)([1, { a: 2 }]));
show("JSON.parse", () => (JSON.parse as any)("[1]").length);
show("Object.keys", () => (Object.keys as any)({ a: 1 }).join());
show("Object.freeze", () => (Object.freeze as any)([5]).length);
show("Object.assign", () => (Object.assign as any)({ a: 1 }, { b: 2 }).b);
show("Object.entries", () => (Object.entries as any)({ q: 1 }).join());
show("String.fromCharCode", () => (String.fromCharCode as any)(65, 66));
show("Number.parseInt", () => (Number.parseInt as any)("12px"));
show("Number.isInteger", () => (Number.isInteger as any)(5));
show("Date.now", () => typeof (Date.now as any)());
show("Date.UTC", () => (Date.UTC as any)(1970, 0, 2));
show("Reflect.ownKeys", () => (Reflect.ownKeys as any)({ z: 1 }).join());
show("Symbol.for", () => String((Symbol.for as any)("q")));
show("type arguments", () => (Array.of<number>)(1, 2).length);
show("type arguments, as", () => (Object.values<number> as any)({ a: 3 }).length);
show("type arguments, spread", () => (Array.of<number>)(...[1, 2, 5]).length);
show("spread", () => (Math.max as any)(...[1, 2, 5]));
show("optional call", () => (Math.max as any)?.(1, 2));
show("optional call, direct", () => Array.isArray?.([]));
show("console.log", () => (console.log as any)("logged"));
(Promise.resolve as any)(4).then((v: number) => console.log("Promise.resolve", v));
function shadowed(Math: any) { return (Math.max as any)(1, 2); }
show("shadowed", () => shadowed({ max: () => "own" }));
async function inAsync() {
  const none = (Array.isArray as any)(), one = (Array.isArray)(await [1]);
  console.log("async", none, one, (Math.max as any)(1, await 7), (JSON.stringify as any)({ a: 1 }));
}
inAsync();
