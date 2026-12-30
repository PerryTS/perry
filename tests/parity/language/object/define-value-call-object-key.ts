// `Object.defineProperty` called as a value under a String or an object: the define creates the property
// under the name the converted key has (ECMA-262 7.1.19 ToPropertyKey), here
// "[object Object]" (28.1.3 Reflect.defineProperty step 2, 20.1.2.4
// Object.defineProperty step 2, B.2.2.2 step 3).
class Key { constructor() { (this as any).z = 1; } }
class Holder { constructor() { (this as any).a = 1; } }
const more = process.argv.length > 40;
const show = (v: any) => {
  if (v === undefined) console.log("none");
  else console.log(typeof v, v.length, String(v));
};
const made: any = new Key();
const key: any = more ? "a" : made;

const n1: any = new Holder();
const define: any = [Object.defineProperty, Reflect.defineProperty][more ? 1 : 0];
define(n1, key, { value: "s" });
show(n1["[object Object]"]);
show(n1.a);
