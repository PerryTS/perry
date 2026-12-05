var ks = Object.defineProperty;
var Rn = Object.getOwnPropertyDescriptor;
var y = (n13: any, i6: any, e: any, t: any) => {
  for (var r = t > 1 ? void 0 : t ? Rn(i6, e) : i6, s2 = n13.length - 1, o3; s2 >= 0; s2--) (o3 = n13[s2]) && (r = (t ? o3(i6, e, r) : o3(r)) || r);
  return t && r && ks(i6, e, r), r;
};
var m = (n13: any, i6: any) => (e: any, t: any) => i6(e, t, n13);
var Kr = new Map();
function F(n13: any) {
  if (Kr.has(n13)) return Kr.get(n13);
  let i6: any = function(e: any, t: any, r: any) {
    if (arguments.length !== 3) throw new Error("@IServiceName-decorator can only be used to decorate a parameter");
    Pn(i6, e, r);
  };
  return i6._id = n13, Kr.set(n13, i6), i6;
}
function Pn(n13: any, i6: any, e: any) {
  i6.di$target === i6 ? i6.di$dependencies.push({ id: n13, index: e }) : (i6.di$dependencies = [{ id: n13, index: e }], i6.di$target = i6);
}
var D = F("BufferService");
var R = F("OptionsService");
var et: any = class {
  constructor(a: any, b: any) {}
};
et = y([m(0, D), m(1, R)], et);
var dt: any = class {
  constructor(a: any) {}
};
dt = y([m(0, R)], dt);
function Yn(n13: any, i6: any, e: any) {
  let t: any = null, r: any = null;
  if (typeof e.value == "function" ? (t = "value", r = e.value, r.length !== 0 && console.warn("zero parameters")) : typeof e.get == "function" && (t = "get", r = e.get), !r || !t) throw new Error("not supported");
  let s2 = `$memoize$${i6}`, o3 = e;
  o3[t] = function(this: any, ...a2: any[]) {
    return this.hasOwnProperty(s2) || Object.defineProperty(this, s2, { configurable: false, enumerable: false, writable: false, value: r.apply(this, a2) }), this[s2];
  };
}
class G {
  dispose() {}
}
var K: any = class K2 extends G {
  static addTarget(e: any) {
    if (!K2.isTouchDevice()) return 0;
    return 1;
  }
  static isTouchDevice() {
    return 1 > 0;
  }
};
K._holdDelay = 700, y([Yn], K, "isTouchDevice", 1);
console.log(K.addTarget(1), new et(1, 2), new dt(3));
