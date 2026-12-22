// #17139: the method is read before a spread argument is copied, so a getter
// that writes the spread array through an alias is observed.
function issueShape() {
  const o: any = { xs: [], get m() { this.xs[0] = 2; return (x: number) => x; } };
  const xs = [1];
  o.xs = xs;
  return o.m(...xs);
}
console.log("issue", issueShape());

const o: any = {
  xs: [] as number[],
  get m() {
    this.xs[0] = 2;
    return (...a: number[]) => a.join(",");
  },
};
const xs = [1, 1];
o.xs = xs;
console.log("local", o.m(...xs));

function viaParam(r: any, ys: number[]) {
  ys[0] = 1;
  return r.m(...ys);
}
console.log("param", viaParam(o, xs));

const key = "m";
xs[0] = 1;
console.log("computed", o[key](...xs));

const p = new Proxy({} as any, {
  get(_t, k) {
    xs[1] = 3;
    return k === "m" ? (...a: number[]) => a.join(",") : undefined;
  },
});
xs[1] = 1;
console.log("proxy", p.m(...xs));
console.log("literal", o.m(...[7, 8]));
