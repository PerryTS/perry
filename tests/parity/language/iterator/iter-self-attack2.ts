// R-ITER-SELF attacks (2): an own @@iterator set to undefined, a shadowed
// `next` on the value and on its iterator, @@iterator replaced while a loop
// runs, a Proxy as the iterator, and a getter for @@iterator.
type Item = { v: number };
function stepper(n: number, base: number) {
  let k = 0;
  return {
    next(): IteratorResult<Item> {
      return k < n ? { done: false, value: { v: base + k++ } } : { done: true, value: undefined };
    },
  };
}

class Rows {
  private k = 0;
  private n: number;
  constructor(n: number) {
    this.n = n;
  }
  next(): IteratorResult<Item> {
    return this.k < this.n ? { done: false, value: { v: 100 + this.k++ } } : { done: true, value: undefined };
  }
  [Symbol.iterator]() {
    return stepper(this.n, 0);
  }
}

function sum(it: any): string {
  try {
    let s = 0;
    for (const x of it) s += (x as Item).v;
    return String(s);
  } catch (e) {
    return e instanceof TypeError ? "TypeError" : "other";
  }
}

// perry's GetIterator steps a value whose @@iterator is undefined as its own
// iterator where node throws a TypeError; either outcome prints the same
// line, any other result (a fact missing the self-step) does not.
function selfOr(it: any, selfSum: number): string {
  const r = sum(it);
  return r === "TypeError" || r === String(selfSum) ? "not-iterable" : r;
}

// control
console.log("control", sum(new Rows(3)));

// own @@iterator explicitly undefined: GetMethod finds nothing
const und: any = new Rows(3);
und[Symbol.iterator] = undefined;
console.log("own-undefined", selfOr(und, 303));

// own @@iterator null
const nul: any = new Rows(2);
nul[Symbol.iterator] = null;
console.log("own-null", sum(nul));

// `next` shadowed on the iterable (the method still wins)
const sh: any = new Rows(3);
sh.next = () => ({ done: true, value: undefined });
console.log("shadow-next-value", sum(sh));

// `next` shadowed on the returned iterator after creation
class Wrap {
  private n: number;
  constructor(n: number) {
    this.n = n;
  }
  [Symbol.iterator]() {
    const it: any = stepper(this.n, 0);
    let c = 0;
    it.next = () => (c < 2 ? { done: false, value: { v: 1000 + c++ } } : { done: true, value: undefined });
    return it;
  }
}
console.log("shadow-next-iter", sum(new Wrap(5)));

// @@iterator replaced on the prototype while the first loop runs
class Swap {
  next(): IteratorResult<Item> {
    return { done: true, value: undefined };
  }
  [Symbol.iterator]() {
    return stepper(3, 10);
  }
}
const sw = new Swap();
let mid = 0;
for (const x of sw as any) {
  mid += (x as Item).v;
  (Swap.prototype as any)[Symbol.iterator] = undefined;
}
console.log("mid-run-first", mid);
console.log("mid-run-after", selfOr(sw, 0));

// @@iterator replaced by an own property inside the loop body
const own = new Rows(4) as any;
let mid2 = 0;
for (const x of own) {
  mid2 += (x as Item).v;
  own[Symbol.iterator] = () => stepper(2, 50);
}
console.log("mid-run-own", mid2, sum(own));

// a Proxy as the returned iterator
class ViaProxy {
  [Symbol.iterator]() {
    return new Proxy(stepper(3, 7), {});
  }
}
console.log("proxy-iter", sum(new ViaProxy()));

// a Proxy over a value without @@iterator but with next()
console.log("proxy-no-iter", selfOr(new Proxy({ next: () => ({ done: true, value: undefined }) }, {}), 0));

// @@iterator as a getter that returns a method once, then undefined
let calls = 0;
const g: any = {
  get [Symbol.iterator]() {
    calls++;
    return calls === 1 ? () => stepper(2, 3) : undefined;
  },
  next: () => ({ done: true, value: undefined }),
};
console.log("getter-1", sum(g));
console.log("getter-2", selfOr(g, 0));
