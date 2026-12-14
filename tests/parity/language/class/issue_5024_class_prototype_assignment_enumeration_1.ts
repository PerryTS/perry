// Regression test for the #5024 follow-up: methods added to a class prototype by plain ASSIGNMENT
// (`Class.prototype.m = fn`) must be enumerable own properties of the reflective `Class.prototype`
// object, so `for…in` / `Object.keys` / `in` / `hasOwnProperty` see them — while methods added via ...
// Base/derived classes with a method added by assignment on each prototype —
// the shape zod's `b1` trait factory produces (`class A extends Y` + proto
// method assignment).
class Base { }
(Base as any).prototype.optional = function () { return "OPT"; };
class Derived extends Base { }
(Derived as any).prototype.int = function () { return "INT"; };

// `for…in` over the prototype must enumerate own + inherited assignment-added
// methods (Node: ["int","optional"]).
const forin: string[] = [];
for (const k in (Derived as any).prototype) forin.push(k);
console.log("forin:", forin.sort().join(","));

// And over a real instance.
const inst: any = new Derived();
const instKeys: string[] = [];
for (const k in inst) instKeys.push(k);
console.log("inst:", instKeys.sort().join(","));

// Object.keys / `in` / hasOwnProperty agree.
console.log("keys:", JSON.stringify(Object.keys((Derived as any).prototype).sort()));
console.log("in:", ("int" in (Derived as any).prototype) && ("optional" in (Derived as any).prototype));
console.log("hasOwn:", (Derived as any).prototype.hasOwnProperty("int"));
