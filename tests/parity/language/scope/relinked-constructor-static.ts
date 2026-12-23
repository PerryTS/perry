// `Uint8Array.from` is inherited from %TypedArray%. A program that calls it
// directly may not give Uint8Array another prototype: the call would ignore it.
const c: any = JSON.parse("{}");
const bytes: any = c.a ? c : Uint8Array;
const parent = Object.getPrototypeOf(bytes);
function relink(how: string, set: () => unknown) {
  try {
    set();
    console.log(how, "done");
  } catch (e) {
    console.log(how, (e as Error).name, (e as Error).message);
  }
}
relink("same", () => Object.setPrototypeOf(bytes, parent));
relink("Object", () => Object.setPrototypeOf(bytes, { from: () => "relinked" }));
relink("Reflect", () => Reflect.setPrototypeOf(bytes, null));
relink("__proto__", () => (bytes.__proto__ = {}));
console.log(Uint8Array.from([1]).length, Object.getPrototypeOf(bytes) === parent);
// Nothing is called through this one.
relink("other", () => Object.setPrototypeOf(Int16Array, { made: 1 }));
console.log((Int16Array as any).made);
