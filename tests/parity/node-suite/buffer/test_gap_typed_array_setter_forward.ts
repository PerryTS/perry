const v: any = new Int32Array(2);
let log = "";
const p = new Proxy({}, {
  set(t, k, val, r) {
    log += String(k) + "/" + (r === v) + ",";
    return Reflect.set(t, k, val, r);
  }
});
Object.setPrototypeOf(v, p);
console.log(Reflect.set(v, "name", 3), Reflect.set(v, "name", 4), log, v.name, Object.hasOwn(v, "name"));
const x: any = new Float64Array(2);
Object.setPrototypeOf(x, null);
console.log(Reflect.set(x, "x", 5), x.x);
