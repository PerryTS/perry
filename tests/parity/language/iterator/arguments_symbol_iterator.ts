// `arguments[Symbol.iterator]` is `Array.prototype.values`: the iterator yields
// the arguments, a value of any kind.
class Box { v: any = 1; get() { return this.v; } }
const box = new Box();
function first(..._: any[]) {
  box.v = (arguments as any)[Symbol.iterator]().next().value;
}
first("text");
console.log(box.get() + 1, typeof box.v);
first({ k: 2 });
console.log(box.get().k + 1, typeof box.v);
function call(..._: any[]) {
  const it = (arguments as any)[Symbol.iterator]();
  it.next();
  console.log(it.next().value("second"), it.next().done);
}
call(0, (x: string) => x + "!");
console.log(Array.prototype.values === (function () { return (arguments as any)[Symbol.iterator]; })());
