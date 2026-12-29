// An object without own keys has an empty table; a function has none.
console.table(new Date(0));
console.table(/x/g);
console.table(new Error("message"));
console.table(Object.assign(new Date(0), { a: 1, b: { c: 2 } }));
console.table(function named() {});
console.table(Symbol("s"));
console.table(new Date(0), ["a"]);

// The rows of a Proxy are read after one look at each key.
let looks = 0;
const once = new Proxy({ first: { a: 1 }, second: 2 } as any, {
  getOwnPropertyDescriptor: (target, key) => (looks++ < 2 ? Reflect.getOwnPropertyDescriptor(target, key) : undefined),
});
console.table(once);
console.log(looks);
console.table([new Proxy({ a: 1 }, { ownKeys: (target) => (looks++, Reflect.ownKeys(target)) })]);
console.log(looks);
