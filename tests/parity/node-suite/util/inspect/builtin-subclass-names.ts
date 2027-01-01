// The class of an instance of a subclass of a built-in class, as console.log names it.
class List extends Array {} class Table extends Map {} class Names extends Set {} class Bytes extends Uint8Array {} class Day extends Date {}
class Task extends Promise<any> {} class Deep extends List {} class Re extends RegExp {} class Er extends Error {} class WM extends WeakMap {} class WS extends WeakSet {}
class AB extends ArrayBuffer {} class DV extends DataView {} class Num extends Number {} class Str extends String {} class Fn extends Function {} class Bf extends Float64Array {}
class WR extends WeakRef<any> {}
console.log(new List(), new Deep(3), List.of(1)); const l: any = new List(1,2); l.x = 1; console.log(l, [l], { l });
console.log(new Table(), new Names(), new Bytes(0), new Day(NaN)); const t: any = new Table([["a", { b: 1 }]]); t.z = 2; console.log(t, [t]);
const d: any = new Day(0); d.q = 1; console.log(d, [new Day(0)]);
console.log(new Re("a", "g"), new WM(), new WS(), new AB(2), new DV(new AB(2)), new Num(3), new Str("ab"), new Bf(1));
console.log(Task.resolve(1), Task.resolve({a:1}), new Task(() => {}), Promise.resolve(2));
const rej: any = Task.reject(3); rej.catch(() => {}); console.log(rej);
const anon = (B: any) => class extends B {}; console.log(new (anon(Array))(1, 2), new (anon(Map))(), new (anon(Date))(0));
const mk = () => class Inner extends Array {}; mk(); const I: any = mk(); console.log(I.from([1]), new I(), I);
class Tagged extends Map { get [Symbol.toStringTag]() { return "Tg"; } } console.log(new Tagged([[1, 2]]));
class TA extends Array { get [Symbol.toStringTag]() { return "Tg"; } } console.log(TA.from([1]));
const np: any = [1, 2]; Object.setPrototypeOf(np, null); console.log(np); const nm: any = new Map([[1, 2]]); Object.setPrototypeOf(nm, null); console.log(nm);
console.log(l.map((x: number) => x + 1), l.slice(0, 1), l.filter(() => false)); console.log(new Bytes(4).subarray(1), new Bytes(2).map((x) => x + 1));
console.log([[[new List(1, 2)]]], [[[new Table()]]], [[[[new Table([[1,2]])]]]]);
console.log(new Table([[1, 2]]).entries(), new Names([1]).values());
