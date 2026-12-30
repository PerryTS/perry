// `__lookupSetter__` (ECMA-262 B.2.2.5) called under a method name made at
// run time returns the setter, and a call of it runs the setter.
class Holder { constructor() { (this as any).a = 1; } }
const show = (v: any) => {
  if (v === undefined) console.log("none");
  else console.log(typeof v, v.length, String(v));
};
let seen: any;
const n: any = new Holder();
n.__defineSetter__("x", (v: any) => { seen = v; });
const lookup = ["__lookup", "Setter__"].join("");
const s = n[lookup]("x");
if (typeof s === "function") s.call(n, "called");
show(seen);
