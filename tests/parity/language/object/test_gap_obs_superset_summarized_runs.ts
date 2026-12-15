// A summarized function's locals are read off its shared body. A value only
// a call computes (a Proxy element read, a branch inside a nested for-in)
// must reach that body too: the compiler used to treat these locals as the
// constant 0 (printed 3, 0 and 0 here).
function viaProxy(bs: any): number {
  let s = 0;
  for (let i = 0; i < bs.length; i++) s += bs[i].x;
  return s;
}
console.log(viaProxy(new Proxy([{ x: 1 }, { x: 2.5 }], {})));

function nested(src: any): number {
  let h = 0;
  for (const u in src) {
    for (const p in src[u]) {
      const v = src[u][p];
      if (v.length !== undefined) {
        for (let i = 0; i < v.length; i++) h += 0.5;
      }
    }
  }
  return h;
}
console.log(nested({ a: { l: [1, 2, 3] } }));

class V {
  n: number;
  constructor(n: number) { this.n = n; }
  clone(): V { return new V(this.n + 1); }
}
function cloneUniforms(src: any): any {
  const dst: any = {};
  for (const u in src) {
    dst[u] = {};
    for (const p in src[u]) {
      const property = src[u][p];
      if (property instanceof V) {
        dst[u][p] = property.clone();
      } else if (property.length !== undefined) {
        let h = 0;
        for (let i = 0; i < property.length; i++) h += 0.5;
        dst[u][p] = h;
      } else {
        dst[u][p] = property;
      }
    }
  }
  return dst;
}
const out = cloneUniforms({ a: { value: new V(1), list: [new V(10), new V(20)], tag: "t" } });
console.log(out.a.list, out.a.value.n, out.a.tag);
