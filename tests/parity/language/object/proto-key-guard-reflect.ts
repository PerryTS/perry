// DECISIONS 217 (deliberate difference from Node): Reflect.set with a key
// that is not the literal "__proto__" stops the program (exit 70) when the
// key is "__proto__". Node sets the prototype.
const P = { tag: "P" };
const k = ["__pro", "to__"].join("");
const o: any = {};
console.log("before", Reflect.set(o, "a", 1), o.a);
Reflect.set(o, k, P);
console.log("after", o.tag);
