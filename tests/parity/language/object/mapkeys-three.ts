// R-MAP-KEYS: Object.defineProperties / Object.create with a map whose keys
// were stored by name and under a Number key (three.js's Node prototype
// setup): the keys the map holds at the call, no others.
function early(n: any) { return n[1]; }
class Node { nodeType: string; constructor(t: string) { this.nodeType = t; } }
class SplitNode extends Node {
  node: any; components: any;
  constructor(n: any, c: any) { super("split"); this.node = n; this.components = c; }
}
const proto: any = {};
function setProtoSwizzle(property: string) {
  proto[property] = {
    get(this: any) {
      this._cache = this._cache || {};
      let split = this._cache[property];
      if (split === undefined) { split = new SplitNode(this, property); this._cache[property] = split; }
      return split;
    },
    set(this: any, value: any) { this[property].nodeType = value; },
  };
}
for (const s of ["x", "y", "z", "w"]) setProtoSwizzle(s);
setProtoSwizzle("xy"); setProtoSwizzle("zyx");
for (let i = 0; i < 4; i++) {
  proto[i] = {
    get(this: any) { this._cache = this._cache || {}; let e = this._cache[i]; if (e === undefined) { e = new SplitNode(this, i); this._cache[i] = e; } return e; },
    set(this: any, v: any) { this[i].nodeType = v; },
  };
}
Object.defineProperties(Node.prototype, proto);
// Stored after the call: never defined on Node.prototype.
proto.late = { get() { return "late"; } };
proto[7] = { get() { return "seven"; } };

class C extends Node { constructor() { super("c"); } }
const c: any = new C();
const names = Object.getOwnPropertyNames(Node.prototype).map((k) => {
  const d: any = Object.getOwnPropertyDescriptor(Node.prototype, k);
  return k + ":" + (d.get ? "g" : "") + (d.set ? "s" : "") + ("value" in d ? "v" : "") + (d.enumerable ? "E" : "") + (d.configurable ? "C" : "");
});
console.log(names.join(" "));
const s = c.zyx, e = c[2], e2 = c["2"];
console.log(s.constructor.name, s.components, c.zyx === s, e.constructor.name, e === e2, e.components, c.xy.components);
console.log("missing", c.late, c[7], c.notAKey, c[40], "zyx" in c, 2 in c, "late" in c, 7 in c, 40 in c);
console.log("early", early(c).components, early(c) === c[1]);
c.x = "set-x"; c[3] = "set-3";
console.log(c.x.nodeType, c[3].nodeType, c.nodeType);
const o2: any = Object.create(Node.prototype, proto);
console.log(Object.getOwnPropertyNames(o2).join(","), typeof o2.late, o2.late, o2[7]);
console.log(o2.y.components, o2[0].components, o2.zyx.node === o2);
