const indexed: any = {};
indexed[0] = 1;
const name: string = "constructor";
console.log(indexed.constructor === Object, indexed[name] === Object, "constructor" in indexed, Object.keys(indexed));
const other: any = { a: 1 };
other[3] = 1;
other.constructor = "mine";
console.log(other.constructor, JSON.stringify(other), other.toString());

const proto: any = Object.defineProperty({}, "7", { set() { console.log("setter"); }, configurable: true });
const readonly: any = Object.defineProperty({}, "7", { value: 0, configurable: true });
for (const parent of [proto, readonly]) {
  const own: any = Object.create(parent);
  Object.defineProperty(own, "7", { value: 1, writable: true, enumerable: true, configurable: true });
  const k: any = 7;
  own[7] = 2;
  console.log(own[7]);
  own["7"] = 3;
  console.log(own[7]);
  own[k] = 4;
  console.log(own[7], Reflect.set(own, k, 5), own[7]);
}

const views = [new Uint8Array(4), new Float64Array(2), Buffer.alloc(4)];
for (const view of views) {
  const linked: any = { z: 1 };
  Object.setPrototypeOf(linked, view);
  linked[5] = 1;
  linked["-0"] = 1;
  linked["1.5"] = 1;
  linked[1] = 2;
  linked.y = 3;
  const literal: any = { __proto__: view, z: 1 };
  literal[5] = 1;
  console.log(Object.keys(linked).join(), Object.keys(literal).join(), Reflect.set(linked, "9", 1), 9 in linked);
}

const symbol = Symbol("s");
const mixed: any = { [symbol]: 1, 1: "one" };
const asSymbol: any = { [Symbol.toPrimitive]: () => symbol };
console.log(Object.hasOwn(mixed, new Number(1) as any), Object.hasOwn(mixed, [1] as any), Object.hasOwn(mixed, new Number(2) as any));
console.log(Object.hasOwn(mixed, asSymbol), mixed.hasOwnProperty(new String("1")), mixed.propertyIsEnumerable(new Number(1)));
