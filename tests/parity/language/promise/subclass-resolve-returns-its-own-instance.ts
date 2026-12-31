// PromiseResolve (ECMA-262 27.2.4.7.1): `C.resolve(p)` is `p` when `p` is a
// promise whose `constructor` is `C`, for a class that extends Promise too.
class P<T> extends Promise<T> {}
class Fielded<T> extends Promise<T> {
  tag = "f";
}
class Constructed<T> extends Promise<T> {
  constructor(executor: any) {
    super(executor);
  }
}
class Derived<T> extends P<T> {}

for (const [name, C] of [
  ["P", P],
  ["Fielded", Fielded],
  ["Constructed", Constructed],
  ["Derived", Derived],
] as any) {
  const p = new C((resolve: any) => resolve(1));
  console.log(name, C.resolve(p) === p, Promise.resolve.call(C, p) === p, Promise.resolve(p) === p);
}

const derived = new Derived<number>((resolve) => resolve(1));
console.log("of a derived class", P.resolve(derived) === (derived as any), P.resolve(derived) instanceof Derived);
const native = Promise.resolve(1);
console.log("native", P.resolve(native) === (native as any), P.resolve(native) instanceof P);

const relabelled: any = new P((resolve) => resolve(2));
relabelled.constructor = Fielded;
console.log("own constructor", P.resolve(relabelled) === relabelled, Fielded.resolve(relabelled) === relabelled);

let reads = 0;
const watched: any = new P((resolve) => resolve(3));
Object.defineProperty(watched, "constructor", {
  get() {
    reads++;
    return P;
  },
});
console.log("one read", P.resolve(watched) === watched, reads);

const broken: any = new P((resolve) => resolve(4));
Object.defineProperty(broken, "constructor", {
  get() {
    throw new Error("constructor read");
  },
});
try {
  P.resolve(broken);
  console.log("no error");
} catch (error: any) {
  console.log(error.message);
}

// The result is the argument, so a write through one is seen through the other.
class Box<T> extends Promise<T> {
  count = 0;
}
function bump(b: any) {
  b.count = b.count + 1;
  return b.count;
}
const box = new Box<number>((resolve) => resolve(5));
const same: any = Box.resolve(box);
for (let i = 0; i < 3; i++) bump(same);
same.count = "three";
console.log("shared", box.count);

const order: string[] = [];
const p = P.resolve(6);
P.resolve(p).then(() => order.push("resolve"));
P.all([p]).then(() => order.push("all"));
P.race([p]).then(() => order.push("race"));
p.finally(() => p).then(() => order.push("finally"));
let turns = Promise.resolve();
for (let i = 0; i < 12; i++) turns = turns.then(() => void order.push(String(i)));
turns.then(() => console.log(order.join(" ")));
