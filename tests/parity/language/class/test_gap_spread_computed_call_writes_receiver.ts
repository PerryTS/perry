// `o[k](...xs)` runs an inherited method with `this` = `o`: here it replaces a
// field of the literal by an accessor.
const key = (): any => ["__define", "Getter__"].join("");
function once(k: any, list: any[]) {
  const o = { a: 1, b: 2 };
  (o as any)[k](...list);
  return o.a + 1;
}
function inLoop(k: any, list: any[]) {
  const o = { a: 1, b: 2 };
  let last: any;
  for (let i = 0; i < 2; i++) {
    last = o.a + 1;
    (o as any)[k](...list);
  }
  return last;
}
const list: any[] = ["a", () => "s"];
console.log(once(key(), list));
console.log(inLoop(key(), list));
export {};
