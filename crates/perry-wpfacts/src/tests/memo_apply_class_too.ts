var ks = Object.defineProperty;
var Rn = Object.getOwnPropertyDescriptor;
var y = (n13: any, i6: any, e: any, t: any) => {
  for (var r = t > 1 ? void 0 : t ? Rn(i6, e) : i6, s2 = n13.length - 1, o3; s2 >= 0; s2--) (o3 = n13[s2]) && (r = (t ? o3(i6, e, r) : o3(r)) || r);
  return t && r && ks(i6, e, r), r;
};
function Yn(n13: any, i6: any, e: any) {
  let t: any = null, r: any = null;
  if (typeof e.value == "function" ? (t = "value", r = e.value, r.length !== 0 && console.warn("zero parameters")) : typeof e.get == "function" && (t = "get", r = e.get), !r || !t) throw new Error("not supported");
  let s2 = `$memoize$${i6}`, o3 = e;
  o3[t] = function(this: any, ...a2: any[]) {
    return this.hasOwnProperty(s2) || Object.defineProperty(this, s2, { configurable: false, enumerable: false, writable: false, value: r.apply(this, a2) }), this[s2];
  };
}
class H { m = 3; }
const h = new H();
class K {
  static isTouchDevice() {
    return h;
  }
}
y([Yn], K, "isTouchDevice", 1);
class D {}
y([Yn], D);
const v = K.isTouchDevice();
(globalThis as any).g = (K as any).other;
console.log(h.m);
