// R-ITER-SELF attacks: values whose `@@iterator` may be missing, not
// callable, a Proxy's, or changed after the object was made.
type Item = { v: number };
function stepper(n: number) {
  let k = 0;
  return {
    next(): IteratorResult<Item> {
      return k < n ? { done: false, value: { v: k++ } } : { done: true, value: undefined };
    },
  };
}

class Gen {
  private k = 0;
  private n: number;
  constructor(n: number) {
    this.n = n;
  }
  next(): IteratorResult<Item> {
    return this.k < this.n ? { done: false, value: { v: 10 + this.k++ } } : { done: true, value: undefined };
  }
  [Symbol.iterator]() {
    return stepper(this.n);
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

// control: the method
console.log("method", sum(new Gen(3)));
// a non-callable own @@iterator throws
const nc: any = new Gen(3);
nc[Symbol.iterator] = 42;
console.log("non-callable", sum(nc));
// a Proxy forwarding everything
console.log("proxy", sum(new Proxy(new Gen(4), {})));
// a Proxy whose get trap gives another iterator method
const px = new Proxy(new Gen(2), {
  get(t, k, r) {
    if (k === Symbol.iterator) return () => stepper(5);
    return Reflect.get(t, k, r);
  },
});
console.log("proxy-trap", sum(px));
// prototype swapped after creation
class Other {
  [Symbol.iterator]() {
    return stepper(6);
  }
}
const sw: any = new Gen(3);
Object.setPrototypeOf(sw, Other.prototype);
console.log("swapped", sum(sw));
// a class whose method is replaced on the prototype later
class Late {
  next(): IteratorResult<Item> {
    return { done: true, value: undefined };
  }
  [Symbol.iterator]() {
    return stepper(1);
  }
}
const late = new Late();
console.log("late-before", sum(late));
(Late.prototype as any)[Symbol.iterator] = function () {
  return stepper(7);
};
console.log("late-after", sum(late));
