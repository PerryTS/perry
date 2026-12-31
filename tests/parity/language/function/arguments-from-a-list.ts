// `f(...list)`: the arguments are what the list's iterator gives, whatever the
// callee is and however long the list is.
const rest = (...list: any[]) => `${list.length}:${list.map((v) => (typeof v === "string" ? `'${v}'` : String(v))).join()}`;
const fixed = (a?: any, b?: any, c = "default") => `${String(a)},${String(b)},${String(c)}`;
function own() { return `${arguments.length}:${Array.from(arguments).map(String).join()}`; }
function both(a: any, ...list: any[]) { return `${String(a)}|${list.length}|${arguments.length}`; }
const lists: any[][] = [[], [1], [1, "two"], [1, 2, 3, 4], [undefined, null, NaN, true, 5n], [1, , 3], [, ,], Array.from({ length: 40 }, (_, i) => i), new Array(3)];
for (const f of [rest, fixed, own, both] as any[]) for (const list of lists) {
  console.log(f(...list), "|", f("x", ...list), "|", f(...list, "y"), "|", f("x", ...list, ...list, "y"));
}
console.log(rest(..."héy"), rest(...new Set([1, 2, 2])), rest(...new Map([[1, 2]])), rest(...new Uint8Array([7, 8])));
console.log(Math.max(...[3, 9, 2]), String.fromCharCode(...[72, 105]), rest(...(function* () { yield 1; yield 2; })()));
// The arguments are taken before the call.
{
  const list = [1, 2, 3];
  const change = (...taken: any[]) => { list.length = 0; list.push(9, 9); taken.push("own"); return taken.join(); };
  console.log(change(...list), list.join(), change(...list), list.join());
}
class Base { all: any[]; constructor(...all: any[]) { this.all = all; } }
class Child extends Base { constructor(...all: any[]) { super(...all, "child"); } }
class Same extends Base {}
for (const list of lists) console.log(rest(...new Base(...list).all), rest(...new Child(...list).all), rest(...new Same(0, ...list).all));
class Methods {
  list(...all: any[]) { return all.length; }
  #hidden(...all: any[]) { return all.join("+"); }
  open(list: any[]) { return this.#hidden(...list) + this.#hidden("x", ...list); }
  static make(...all: any[]) { return all.length; }
}
console.log(new Methods().list(...[1, 2, 3]), new Methods().open([1, 2]), Methods.make(...[1], ...[2, 3]));
for (const bad of [5, null, undefined, {}] as any[]) {
  try { rest(...bad); } catch (e: any) { console.log(e.constructor.name); }
}
try { (undefined as any)(...[1]); } catch (e: any) { console.log(e.constructor.name); }
let notFunction: any = 5;
try { notFunction(...[1]); } catch (e: any) { console.log(e.constructor.name, e.message); }
// A list with accessors, named keys or its own iterator.
{
  const list: any[] = [1, 2, 3];
  Object.defineProperty(list, 1, { get() { return "got"; } });
  console.log(rest(...list), rest("x", ...list));
  const named: any = Object.assign([1, 2], { key: 3 });
  console.log(rest(...named), rest(...Object.freeze([4, 5])));
  const other: any = [1, 2];
  other[Symbol.iterator] = function* () { yield "other"; };
  console.log(rest(...other), new Base(...other).all.join(), rest(0, ...other));
  class Sub extends Array { *[Symbol.iterator](): any { yield "sub"; } }
  console.log(rest(...(Sub.from([1, 2]) as any)));
}
// The values stay alive over collections.
{
  let total = 0;
  const keep: any[] = [];
  const take = (tag: string, ...list: any[]) => { if (list[1].n % 500 === 0) keep.push(list); return tag.length + list[0].length + list[1].n; };
  for (let i = 0; i < 20000; i++) total += take("t" + i, ...["s" + i, { n: i }]);
  console.log(total, keep.length, keep.every((l, i) => l[0] === "s" + i * 500 && l[1].n === i * 500));
}
