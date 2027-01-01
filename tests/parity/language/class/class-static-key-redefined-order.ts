// A static key keeps its place in the own keys when it turns from data into an
// accessor or back, and takes the last place when it is deleted and added.
class A { static a = 1; static b = 2; static c = 3; static m() {} }
Object.defineProperty(A, "a", { get() { return 9; }, enumerable: true, configurable: true });
console.log(Object.keys(A), Object.getOwnPropertyNames(A), A.a);
Object.defineProperty(A, "a", { value: 4 });
console.log(Object.keys(A), Object.getOwnPropertyNames(A), A.a);
Object.defineProperty(A, "m", { get() { return 1; }, enumerable: true });
console.log(Object.keys(A));
class B { static get x() { return 1; } static y = 2; static z = 3; }
Object.defineProperty(B, "x", { value: 5, enumerable: true });
Object.defineProperty(B, "y", { get() { return 1; } });
console.log(Object.keys(B), Reflect.ownKeys(B));
class D { static p = 1; static q = 2; }
const C: any = D;
C.r = 3;
Object.defineProperty(C, "p", { get() { return 1; }, enumerable: true });
delete C.q;
C.q = 4;
const seen: string[] = [];
for (const k in C) seen.push(k);
console.log(Object.keys(C), seen, Object.entries(C), { ...C });

// `prototype` of a class is read-only for every receiver.
const list: any = [];
console.log(Reflect.set(A, "prototype", 1, list), Object.keys(list));
console.log(Reflect.set(A, "prototype", 1), Reflect.set(A, "b", undefined, list), Object.keys(list));
console.log(Reflect.set({}, "prototype", 1, B), Object.getOwnPropertyNames(B));
