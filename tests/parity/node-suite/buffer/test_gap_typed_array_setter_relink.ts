const a: any = new Uint16Array(8);
let seen = 0;
const p = new Proxy(Object.getPrototypeOf(Uint16Array.prototype), { set(t,k,v,r) {
  seen += (r === a ? v : 100);
  return true;
}});
Object.setPrototypeOf(Uint16Array.prototype, p);
a["mark"] = 4;
console.log(Reflect.set(a, "n", 2), seen, Object.hasOwn(a, "mark"));
