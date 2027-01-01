// The prototype of a Date is its link, whatever its `constructor` says.
const at: any = new Date(0);
at.constructor = Array;
console.log(Object.getPrototypeOf(at) === Date.prototype, at instanceof Date, at instanceof Array);
console.log(Symbol.toPrimitive in at, Symbol.iterator in at);

const bare: any = new Date(0);
Object.setPrototypeOf(bare, null);
console.log(Object.getPrototypeOf(bare), Symbol.toPrimitive in bare, bare instanceof Date);

const mark = Symbol("mark");
const linked: any = new Date(0);
Object.setPrototypeOf(linked, { [mark]: undefined });
console.log(mark in linked, Symbol.toPrimitive in linked);

class Day extends Date {
  get [mark]() {
    throw new Error("read");
  }
}
const day = new Day(0);
console.log(Object.getPrototypeOf(day) === Day.prototype, mark in day, Symbol.toPrimitive in day);
