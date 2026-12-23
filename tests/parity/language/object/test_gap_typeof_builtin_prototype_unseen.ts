// Array.prototype is reached without its name. Node replaces the method, a compiled program may refuse the store:
// `typeof` must agree with the value read after it.
const p: any = process.argv[2] ?? "__proto__";
const k: any = process.argv[3] ?? "constructor";
const q: any = process.argv[4] ?? "map";
const list: any = [];
function attempt(name: string, store: () => void) {
  let refused = false;
  try {
    store();
  } catch (e) {
    refused = e instanceof TypeError;
  }
  const read: any = list[name];
  console.log(name, refused === (typeof read === "function"));
  return typeof read;
}
console.log(attempt("slice", () => { list[p].slice = 5; }) === typeof Array.prototype.slice);
console.log(attempt("concat", () => { list.__proto__.concat = 5; }) === typeof Array.prototype.concat);
console.log(attempt("join", () => { (Object.getPrototypeOf([]) as any).join = 5; }) === typeof Array.prototype.join);
console.log(attempt("shift", () => { list[k].prototype.shift = 5; }) === typeof Array.prototype.shift);
console.log(attempt("map", () => { (Object.getPrototypeOf([]) as any)[q] = 5; }) === typeof Array.prototype.map);
console.log(attempt("some", () => { Object.defineProperty(list[p], "some", { value: 5 }); }) === typeof Array.prototype.some);
console.log(attempt("every", () => { delete list[p].every; }) === typeof Array.prototype.every);
