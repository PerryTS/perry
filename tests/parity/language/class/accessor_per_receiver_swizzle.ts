// Rule R-ACC-RECV: cached swizzle getters, defined under many names on one prototype, read on 25 receivers.
class Split { node: any; comps: string; constructor(node: any, comps: string) { this.node = node; this.comps = comps; } }
class N { _cache: any; v: number; constructor(v: number) { this.v = v; } }
const proto: any = {};
function setProtoSwizzle(property: string, altA: string) {
  proto[property] = proto[altA] = {
    get(this: any) {
      this._cache = this._cache || {};
      let split = this._cache[property];
      if (split === undefined) { split = new Split(this, property); this._cache[property] = split; }
      return split;
    },
  };
}
const A = ["x", "y", "z", "w"], B = ["r", "g", "b", "a"];
for (let a = 0; a < 4; a++) {
  setProtoSwizzle(A[a], B[a]);
  for (let b = 0; b < 4; b++) {
    setProtoSwizzle(A[a] + A[b], B[a] + B[b]);
    for (let c = 0; c < 4; c++) {
      setProtoSwizzle(A[a] + A[b] + A[c], B[a] + B[b] + B[c]);
      for (let e = 0; e < 4; e++) setProtoSwizzle(A[a] + A[b] + A[c] + A[e], B[a] + B[b] + B[c] + B[e]);
    }
  }
}
Object.defineProperties(N.prototype, proto);
const n: any = new N(1);
let s = 0;
const n1: any = new N(1); s += (n1.xyz as Split).comps.length;
const n2: any = new N(2); s += (n2.xyz as Split).comps.length;
const n3: any = new N(3); s += (n3.xyz as Split).comps.length;
const n4: any = new N(4); s += (n4.xyz as Split).comps.length;
const n5: any = new N(5); s += (n5.xyz as Split).comps.length;
const n6: any = new N(6); s += (n6.xyz as Split).comps.length;
const n7: any = new N(7); s += (n7.xyz as Split).comps.length;
const n8: any = new N(8); s += (n8.xyz as Split).comps.length;
const n9: any = new N(9); s += (n9.xyz as Split).comps.length;
const n10: any = new N(10); s += (n10.xyz as Split).comps.length;
const n11: any = new N(11); s += (n11.xyz as Split).comps.length;
const n12: any = new N(12); s += (n12.xyz as Split).comps.length;
const n13: any = new N(13); s += (n13.xyz as Split).comps.length;
const n14: any = new N(14); s += (n14.xyz as Split).comps.length;
const n15: any = new N(15); s += (n15.xyz as Split).comps.length;
const n16: any = new N(16); s += (n16.xyz as Split).comps.length;
const n17: any = new N(17); s += (n17.xyz as Split).comps.length;
const n18: any = new N(18); s += (n18.xyz as Split).comps.length;
const n19: any = new N(19); s += (n19.xyz as Split).comps.length;
const n20: any = new N(20); s += (n20.xyz as Split).comps.length;
const n21: any = new N(21); s += (n21.xyz as Split).comps.length;
const n22: any = new N(22); s += (n22.xyz as Split).comps.length;
const n23: any = new N(23); s += (n23.xyz as Split).comps.length;
const n24: any = new N(24); s += (n24.xyz as Split).comps.length;
const n25: any = new N(25); s += (n25.xyz as Split).comps.length;
console.log(s);
