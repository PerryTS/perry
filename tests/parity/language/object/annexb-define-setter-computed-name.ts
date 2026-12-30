// `__defineSetter__` (ECMA-262 B.2.2.3) called under a method name made at
// run time: the setter runs at a store to the converted key.
class Key { constructor() { (this as any).z = 1; } }
class Holder { constructor() { (this as any).a = 1; } }
const show = (v: any) => {
  if (v === undefined) console.log("none");
  else console.log(typeof v, v.length, String(v));
};
let stored: any;
const n2: any = new Holder();
const define = ["__define", "Setter__"].join("");
n2[define](new Key(), (v: any) => { stored = v; });
n2["[object Object]"] = "stored";
show(stored);
