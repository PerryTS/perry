// The `Iterator` global (ECMA-262 27.1.3): read through the global object and
// by name it is the one constructor, its `prototype` is %IteratorPrototype%.
const viaGlobal: any = (globalThis as any).Iterator;
console.log("truthy:", viaGlobal ? "yes" : "no");
console.log("typeof:", typeof viaGlobal, typeof Iterator);
console.log("same:", viaGlobal === Iterator, (globalThis as any)["Iterator"] === Iterator);
console.log("in:", "Iterator" in globalThis, Object.prototype.hasOwnProperty.call(globalThis, "Iterator"));

const arrayIteratorProto = Object.getPrototypeOf([].values());
const iteratorProto = Object.getPrototypeOf(arrayIteratorProto);
console.log("prototype:", viaGlobal.prototype === iteratorProto, Iterator.prototype === iteratorProto);
console.log("prototype of prototype:", Object.getPrototypeOf(viaGlobal.prototype) === Object.prototype);
console.log("constructor:", iteratorProto.constructor === viaGlobal);

console.log("statics:", typeof viaGlobal.from, typeof viaGlobal.concat);
console.log("static identity:", viaGlobal.from === Iterator.from, (viaGlobal as any).concat === (Iterator as any).concat);
// Perry also has the joint-iteration statics, which the pinned Node lacks.
const jointIteration = ["zip", "zipKeyed"];
console.log("own keys:", Object.getOwnPropertyNames(viaGlobal).filter((k) => !jointIteration.includes(k)).sort().join(","));
console.log("name/length:", viaGlobal.name, viaGlobal.length, viaGlobal.from.name, viaGlobal.from.length);

const globalDesc = Object.getOwnPropertyDescriptor(globalThis, "Iterator")!;
console.log("global descriptor:", globalDesc.value === Iterator, globalDesc.writable, globalDesc.enumerable, globalDesc.configurable);
const protoDesc = Object.getOwnPropertyDescriptor(viaGlobal, "prototype")!;
console.log("prototype descriptor:", protoDesc.writable, protoDesc.enumerable, protoDesc.configurable);

console.log("instanceof:", [].values() instanceof viaGlobal, new Map().keys() instanceof Iterator, ({}) instanceof viaGlobal);
function* gen() {
  yield 1;
  yield 2;
}
console.log("generator instanceof:", gen() instanceof viaGlobal);

const from = viaGlobal.from({
  i: 0,
  next() {
    return this.i < 3 ? { value: this.i++, done: false } : { value: undefined, done: true };
  },
});
console.log("from:", from instanceof viaGlobal, from.toArray().join(","));

class Countdown extends Iterator<number> {
  n: number;
  constructor(n: number) {
    super();
    this.n = n;
  }
  next(): IteratorResult<number> {
    return this.n > 0 ? { value: this.n--, done: false } : { value: undefined, done: true };
  }
}
const countdown = new Countdown(3);
console.log("subclass:", countdown instanceof Iterator, countdown instanceof viaGlobal, Object.getPrototypeOf(Countdown) === viaGlobal);
console.log("subclass helpers:", countdown.map((x) => x * 2).toArray().join(","));

class ViaGlobal extends viaGlobal {
  next() {
    return { value: undefined, done: true };
  }
}
console.log("subclass of the read:", new ViaGlobal() instanceof Iterator, [...new ViaGlobal()].length);

try {
  new viaGlobal();
  console.log("abstract: constructed");
} catch (e) {
  console.log("abstract:", e instanceof TypeError);
}
