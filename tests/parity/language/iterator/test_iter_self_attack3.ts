// R-ITER-SELF attacks (3): a class (not a function) as @@iterator, and a
// getter @@iterator that returns undefined on its second call.
type Item = { v: number };
class Cursor {
  k = 0;
  next(): IteratorResult<Item> {
    return this.k < 3 ? { done: false, value: { v: 10 + this.k++ } } : { done: true, value: undefined };
  }
}
// (a) @@iterator is a class: GetIterator calls it without `new` -> TypeError,
// never the value's own next().
class Rows {
  k = 0;
  next(): IteratorResult<Item> {
    return this.k < 2 ? { done: false, value: { v: 100 + this.k++ } } : { done: true, value: undefined };
  }
}
(Rows.prototype as any)[Symbol.iterator] = Cursor;
function total(it: any): string {
  try {
    let s = 0;
    for (const x of it) s += (x as Item).v;
    return "sum " + s;
  } catch (e) {
    return (e as Error).constructor.name;
  }
}
console.log("a", total(new Rows()));

// (b) a getter for @@iterator: the first read gives a method, the second undefined.
let reads = 0;
class Twice {
  k = 0;
  next(): IteratorResult<Item> {
    return this.k < 2 ? { done: false, value: { v: 7 + this.k++ } } : { done: true, value: undefined };
  }
  get [Symbol.iterator](): any {
    reads++;
    return reads === 1 ? function () { return new Cursor(); } : undefined;
  }
}
const t = new Twice();
console.log("b1", total(t), reads);
// A second for-of over t (the getter now gives undefined) is left out:
// perry iterates a value without @@iterator through its own next() on main
// too, with facts off as well (a pre-existing for-of issue, not R-ITER-SELF).
