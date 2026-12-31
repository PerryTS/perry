// A function inherits from a prototype with an accessor, from which a key was
// deleted, and another key becomes read-only or an accessor after that.
const put = (o: any, k: any, v: any) => {
  try {
    o[k] = v;
    return "ok";
  } catch (e: any) {
    return e.name;
  }
};
class P {
  x() {}
  y() {}
  z() {}
  get acc() { return 1; }
}
const proto: any = P.prototype;
const make = () => {
  const f: any = function () {};
  Object.setPrototypeOf(f, proto);
  return f;
};
const show = (label: string, name: string) => {
  const f = make();
  console.log(label, put(f, name, 1), Object.hasOwn(f, name), put(new P(), name, 1));
};
delete proto.x;
show("deleted", "x");
Object.defineProperty(proto, "y", { writable: false });
show("read-only", "y");
show("plain", "z");
show("getter", "acc");
Object.defineProperty(proto, "z", { set(v) { console.log("set", v); } });
show("setter", "z");
Object.defineProperty(proto, "y", { writable: true });
show("writable again", "y");
