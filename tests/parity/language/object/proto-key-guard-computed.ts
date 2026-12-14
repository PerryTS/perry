// DECISIONS 217 (deliberate difference from Node): by default a write whose
// computed key evaluates to "__proto__" stops the program (exit 70) before the
// write. Node sets the prototype. With --allow-computed-proto-writes perry
// does what Node does (proto-key-allowed.ts). A key the compiler
// folds to the constant "__proto__" (`const k = "__pro" + "to__"`) is the
// literal and sets the prototype in both modes.
const P = { tag: "P" };
function put(o: any, k: string, v: any): void {
  o[k] = v;
}
const o: any = {};
put(o, "a", 1);
console.log("before", o.a);
put(o, ["__pro", "to__"].join(""), P);
console.log("after", o.tag);
