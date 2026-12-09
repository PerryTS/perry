// Regression test for the #5024 follow-up: methods added to a class prototype by plain ASSIGNMENT
// (`Class.prototype.m = fn`) must be enumerable own properties of the reflective `Class.prototype`
// object, so `for…in` / `Object.keys` / `in` / `hasOwnProperty` see them — while methods added via ...
class C { }
// defineProperty data descriptor WITHOUT enumerable:true -> non-enumerable.
Object.defineProperty((C as any).prototype, "m1", { value: () => 1 });
// plain assignment -> enumerable.
(C as any).prototype.m2 = () => 2;
// defineProperty WITH enumerable:true -> enumerable.
Object.defineProperty((C as any).prototype, "m3", { value: () => 3, enumerable: true });

const forin: string[] = [];
for (const k in (C as any).prototype) forin.push(k);
console.log("forin:", forin.sort().join(","));          // m2,m3
console.log("keys:", JSON.stringify(Object.keys((C as any).prototype).sort()));
console.log("m1enum:", Object.getOwnPropertyDescriptor((C as any).prototype, "m1")?.enumerable);
console.log("m2enum:", Object.getOwnPropertyDescriptor((C as any).prototype, "m2")?.enumerable);
console.log("m3enum:", Object.getOwnPropertyDescriptor((C as any).prototype, "m3")?.enumerable);
// All three are still readable / dispatchable regardless of enumerability.
console.log("vals:", (C as any).prototype.m1() + (C as any).prototype.m2() + (C as any).prototype.m3());
