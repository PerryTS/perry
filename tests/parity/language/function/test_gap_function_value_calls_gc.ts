// Calls of function VALUES across collections: the callee allocates enough to
// run several collections, then reads `this`, its closure's captures and each
// argument; the arguments are young objects made just before the call. After
// the call the caller reads the array, the element and the arguments again.
// Every arm a value call can take: an array element `fs[i](x)` (plain body,
// arrow, bound function, rest body, argc below the declared parameters), and
// a method value `o.m(x)` held as own data by several layouts.

let keep: any[] = [];
// About 20 MB of young arrays and objects per call (two or more minors); a few survive so the
// collector also promotes and (when forced) evacuates.
function churn(seed: number): number {
  let sum = 0;
  for (let i = 0; i < 160000; i++) {
    const o: any = { a: i, b: [i, i + 1, seed], s: "c" + (i & 7) };
    sum += o.b[1] - o.a;
    if ((i & 16383) === 0) keep.push(o);
  }
  if (keep.length > 64) keep = keep.slice(32);
  return sum;
}

function arg(v: number) {
  return { v: v, tag: "t" + v, inner: { w: v * 2, list: [v, v + 1] } };
}
function readArg(a: any): number {
  if (a === undefined) return 7;
  return a.v + a.inner.w + a.inner.list[1] + a.tag.length;
}

const capA = { k: 3, name: "capA", nums: [1, 2, 3] };
const capB = { k: 5, name: "capB", nums: [4, 5] };
const self = { k: 11, label: "self" };

function makeFns(): any[] {
  const fs: any[] = [];
  // a plain body: this is the array
  fs.push(function (this: any, a: any, b: any) {
    const c = churn(1);
    return c + this.length + this[0].length + capA.k + capA.nums[2] + capA.name.length + readArg(a) + readArg(b);
  });
  // an arrow: lexical this, captures
  fs.push((a: any, b: any) => churn(2) + capB.k + capB.nums.length + readArg(a) + readArg(b));
  // a bound function: bound this and a bound first argument
  fs.push(
    function (this: any, pre: any, a: any, b: any) {
      return churn(3) + this.k + this.label.length + readArg(pre) + readArg(a) + readArg(b) + capA.k;
    }.bind(self, arg(100)),
  );
  // a rest-parameter body
  fs.push(function (this: any, ...xs: any[]) {
    let t = churn(4) + this.length + xs.length;
    for (let i = 0; i < xs.length; i++) t += readArg(xs[i]);
    return t + capB.k;
  });
  // more parameters than the call passes: argc below the declared count
  fs.push(function (this: any, a: any, b: any, c: any, d: any) {
    return churn(5) + this.length + readArg(a) + readArg(b) + readArg(c) + readArg(d) + capA.nums[0];
  });
  // a body that reads arguments
  fs.push(function (this: any) {
    let t = churn(6) + arguments.length;
    for (let i = 0; i < arguments.length; i++) t += readArg(arguments[i]);
    return t + this.length;
  });
  return fs;
}

function callElement(fs: any[], i: number, round: number): number {
  const a = arg(round * 10 + i);
  const b = arg(round * 10 + i + 1);
  const f = fs[i];
  const r = fs[i](a, b);
  // after the call: the array, the element and the arguments again
  let after = fs.length + (fs[i] === f ? 1 : 0) + readArg(a) + readArg(b);
  after += typeof fs[i] === "function" ? fs[i].length : -1000;
  return r + after;
}

// method values held as own data on several layouts (coloured key `m`)
function makeObjs(): any[] {
  const mk = (x: number, extra: number) => {
    const cap = { add: extra, txt: "cap" + extra };
    return function (this: any, a: any, b: any) {
      return churn(10 + extra) + this.x + this.id.length + cap.add + cap.txt.length + readArg(a) + readArg(b);
    };
  };
  return [
    { x: 1, id: "o1", m: mk(1, 1) },
    { pad: 0, x: 2, id: "o22", m: mk(2, 2) },
    { pad: 0, pad2: "p", x: 3, id: "o333", m: mk(3, 3) },
    { x: 4, id: "o4", m: ((a: any, b: any) => churn(14) + capA.k + readArg(a) + readArg(b)) as any },
    { x: 5, id: "o5", m: function (this: any, x: any) { return churn(15) + this.x + readArg(x); }.bind({ x: 50 }) },
    {
      x: 6,
      id: "o6",
      m: function (this: any, ...xs: any[]) {
        let t = churn(16) + this.x + xs.length;
        for (let i = 0; i < xs.length; i++) t += readArg(xs[i]);
        return t;
      },
    },
    { x: 7, id: "o7", m: function (this: any, a: any, b: any, c: any) { return churn(17) + this.x + readArg(a) + readArg(b) + readArg(c); } },
  ];
}

function callMethod(o: any, round: number): number {
  const a = arg(round * 3 + 1);
  const b = arg(round * 3 + 2);
  const m = o.m;
  const r = o.m(a, b);
  return r + o.x + o.id.length + (o.m === m ? 1 : 0) + readArg(a) + readArg(b);
}

const fs = makeFns();
const objs = makeObjs();
let total = 0;
const perArm: number[] = [];
for (let round = 0; round < 4; round++) {
  for (let i = 0; i < fs.length; i++) {
    const r = callElement(fs, i, round);
    perArm[i] = (perArm[i] || 0) + r;
    total += r;
  }
  for (let j = 0; j < objs.length; j++) {
    const r = callMethod(objs[j], round);
    perArm[fs.length + j] = (perArm[fs.length + j] || 0) + r;
    total += r;
  }
}
console.log("per-arm: " + perArm.join(","));
console.log("caps: " + capA.name + capA.nums.join("") + capB.name + capB.nums.join("") + self.label + self.k);
console.log("objs: " + objs.map((o: any) => o.id + o.x).join(","));
console.log("kept: " + keep.length + " " + (keep[0].b.length === 3 ? "ok" : "bad"));
console.log("total: " + total);
