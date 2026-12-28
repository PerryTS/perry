// Array-literal and argument spread onto a non-empty or growing accumulator:
// element order, holes, element kinds and the sources that are not plain arrays.
const show = (label: string, a: any[]) =>
  console.log(label, a.length, JSON.stringify(a.slice(0, 6)), JSON.stringify(a.slice(-4)), 1 in a);
const nums = Array.from({ length: 40 }, (_, i) => i + 0.5);
const ints = Array.from({ length: 40 }, (_, i) => i);
const objs: any[] = Array.from({ length: 40 }, (_, i) => ({ i }));
const strs = objs.map((o) => "s" + o.i);
const holey: any[] = [1, , 3, , 5, , 7, ,];
show("tail", [...nums, -1]);
show("prepend", [-1, ...objs]);
show("middle", ["a", ...ints, "z"]);
show("two", [...strs, ...objs]);
show("short-after-long", [...objs, ...holey]);
show("holes", [0, ...holey]);
console.log([0, ...holey].indexOf(undefined), Object.keys([...[0], ...holey]).length);
show("empty", [1, ...[], ...[]]);
show("frozen", [1, ...Object.freeze(objs.slice())]);
const tagged: any = objs.slice(); tagged.extra = 1;
show("named", [1, ...tagged]);
const acc: any[] = [];
for (let i = 0; i < 50; i++) acc.push(...[i, { i }]);
show("push-chunks", acc);
acc.push(...acc);
show("self", acc);
const big: any[] = [0];
big.push(...nums);
big.push("x", ...objs);
show("push-grow", big);
const getter = [1, 2, 3, 4];
let reads = 0;
Object.defineProperty(getter, 1, { get: () => (getter.push(100 + reads++), 20), enumerable: true });
show("getter", [0, ...getter]);
const src = [1, 2, 3];
function* mutate() { yield 1; src.push(4); yield 2; }
show("mutation", [...src, ...mutate(), ...src]);
show("kinds", [0, ...new Set([1, 2]), ...new Map([[1, 2]]), ..."héllo", ...new Uint8Array([9, 8]), ...ints.values()]);
let todos: { id: number }[] = [];
for (let i = 0; i < 3000; i++) todos = [...todos, { id: i }];
console.log(todos.length, todos.reduce((s, t) => s + t.id, 0));
let front: number[] = [];
for (let i = 0; i < 3000; i++) front = [i, ...front];
front[0] += 0.25;
console.log(front.length, front.reduce((s, v) => s + v, 0));
const sum = (...xs: any[]) => xs.length + ":" + String(xs[0]) + ":" + String(xs[xs.length - 1]);
console.log(sum(...nums, 1), sum(1, ...holey), sum(...objs.map((o) => o.i), ...holey));
