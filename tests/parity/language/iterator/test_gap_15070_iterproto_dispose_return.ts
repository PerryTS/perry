// %IteratorPrototype%[Symbol.dispose] calls the receiver's own `return`.
const IP = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()));
const it = Object.create(IP);
it.return = function () { console.log("ret", this === it); return { done: true }; };
console.log(it[Symbol.dispose]());
console.log("ok");
