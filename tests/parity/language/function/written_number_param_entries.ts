// Every way a function is entered writes its parameters. Each function here
// steps and assigns its first parameter and is called with Numbers, and once,
// through one kind of entry, with an object nothing else references. The
// object must survive the collections the body triggers and step through its
// `valueOf`, as node does.
function churn(): number {
  let s = 0;
  for (let i = 0; i < 3000; i++) {
    const o = { a: i, b: [i, i + 1, i + 2], c: "s" + i };
    s += o.b.length + o.c.length;
  }
  return s;
}
function mk(tag: string): any {
  return { tag: tag + "#" + tag.length, valueOf() { return 7; } };
}
function pick(): number {
  return churn() > 0 ? 0 : 1;
}
function tryIt(f: () => string): string {
  try {
    return f();
  } catch (e: any) {
    return e.constructor.name;
  }
}
function show(p: any): string {
  return typeof p === "object" && p !== null ? p.tag : typeof p;
}

function fDirect(p: any, n: number): string {
  churn();
  const seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  return seen + ":" + p;
}
const holder: any = {
  byName(p: any, n: number): string {
    churn();
    const seen = show(p);
    for (let i = 0; i < n; i++) p++;
    p = p + 1;
    return seen + ":" + p;
  },
};
class Tower {
  step(p: any, n: number): string {
    churn();
    const seen = show(p);
    while (n-- > 0) p++;
    p = p + 1;
    return seen + ":" + p;
  }
}
class TowerSub extends Tower {}
const closures: any[] = [
  function (p: any, n: number): string {
    churn();
    const seen = show(p);
    for (let i = 0; i < n; i++) p++;
    p = p + 1;
    return seen + ":" + p;
  },
  (p: any, n: number): string => {
    churn();
    const seen = show(p);
    for (let i = 0; i < n; i++) p--;
    p = p - 1;
    return seen + ":" + p;
  },
];
function fBound(p: any, n: number): string {
  churn();
  const seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  return seen + ":" + p;
}
function fBoundArg(p: any, n: number): string {
  churn();
  const seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  return seen + ":" + p;
}
function fApply(p: any, n: number): string {
  churn();
  const seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  return seen + ":" + p;
}
function fCall(p: any, n: number): string {
  churn();
  const seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  return seen + ":" + p;
}
function fReflect(p: any, n: number): string {
  churn();
  const seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  return seen + ":" + p;
}
function Ctor(this: any, p: any, n: number) {
  churn();
  this.seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  this.v = p;
}
class Klass {
  seen: string;
  v: any;
  constructor(p: any, n: number) {
    churn();
    this.seen = show(p);
    for (let i = 0; i < n; i++) p++;
    p = p + 1;
    this.v = p;
  }
}
function fReflectConstruct(this: any, p: any, n: number) {
  churn();
  this.seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  this.v = p;
}
function fMissing(p?: any, n?: any): string {
  churn();
  const seen = show(p);
  p++;
  p = p + 1;
  n++;
  return seen + ":" + p + ":" + n;
}
function fDefault(p: any = mk("default"), n: number = 2): string {
  churn();
  const seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  return seen + ":" + p;
}
function fSpread(p: any, n: number): string {
  churn();
  const seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  return seen + ":" + p;
}
function fThrow(p: any, n: number): string {
  churn();
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  return typeof p + ":" + String(p);
}

function numbers(f: (p: any, n: number) => string): string {
  return f(1, 2) + " " + f(0.5, 1) + " " + f(-0, 0);
}

console.log("direct", numbers(fDirect), fDirect(mk("direct"), 3));
const key = ["byName", "other"][pick()];
console.log("by-name", numbers((p, n) => holder[key](p, n)), holder[key](mk("by-name"), 3));
const towers: Tower[] = [new Tower(), new TowerSub()];
console.log("tower", numbers((p, n) => towers[1].step(p, n)), towers[pick()].step(mk("tower"), 3));
console.log("closure", numbers((p, n) => closures[0](p, n)), closures[0](mk("closure"), 3));
console.log("arrow", numbers((p, n) => closures[1](p, n)), closures[1](mk("arrow"), 3));
const bound = fBound.bind(null);
console.log("bound", numbers(bound), bound(mk("bound"), 3));
const boundArg = fBoundArg.bind(null, mk("bound-arg"));
console.log("bound-arg", numbers(fBoundArg), (boundArg as any)(3));
console.log("apply", numbers(fApply), fApply.apply(null, [mk("apply"), 3]));
console.log("call", numbers(fCall), fCall.call(null, mk("call"), 3));
console.log("reflect", numbers(fReflect), Reflect.apply(fReflect, null, [mk("reflect"), 3]));
const c0 = new (Ctor as any)(1, 2);
const c1 = new (Ctor as any)(mk("construct"), 3);
console.log("construct", c0.seen + ":" + c0.v, c1.seen + ":" + c1.v);
const k0 = new Klass(1, 2);
const k1 = new Klass(mk("class"), 3);
console.log("class", k0.seen + ":" + k0.v, k1.seen + ":" + k1.v);
const r0 = Reflect.construct(fReflectConstruct, [1, 2]);
const r1 = Reflect.construct(fReflectConstruct, [mk("reflect-construct"), 3]);
console.log("reflect-construct", r0.seen + ":" + r0.v, r1.seen + ":" + r1.v);

// Runtime callbacks: the runtime passes the element.
const mapped = [1, 0.5, mk("map")].map(function (p: any, i: number): string {
  churn();
  const seen = show(p);
  for (let k = 0; k < i; k++) p++;
  p = p + 1;
  return seen + ":" + p;
});
console.log("map", mapped.join(" "));
const reduced = [1, 2, mk("reduce")].reduce(function (acc: any, p: any): any {
  churn();
  const seen = show(p);
  p++;
  acc = acc + p;
  return seen === "number" ? acc : acc + seen;
}, 0);
console.log("reduce", reduced);
const sorted = [3, 1, mk("sort"), 2].sort(function (a: any, b: any): number {
  a++;
  b++;
  a = a - b;
  return a;
});
console.log("sort", sorted.map(show).join(","));
let timerOut = "";
function fTimer(p: any, n: number): void {
  churn();
  const seen = show(p);
  for (let i = 0; i < n; i++) p++;
  p = p + 1;
  timerOut += seen + ":" + p + " ";
}
fTimer(1, 2);
setTimeout(fTimer, 0, mk("timer"), 3);
setTimeout(() => console.log("timer", timerOut), 5);
Promise.resolve(mk("then")).then(function (p: any): void {
  churn();
  const seen = show(p);
  p++;
  p = p + 1;
  console.log("then", seen + ":" + p);
});

console.log("missing", fMissing(1, 2), (fMissing as any)(), fMissing(mk("missing")));
console.log("default", fDefault(1, 2), fDefault(), fDefault(undefined, 1), fDefault(mk("explicit"), 1));
const spreadArgs: any[] = [mk("spread"), 3];
console.log("spread", numbers(fSpread), (fSpread as any)(...spreadArgs));

// A value whose step throws or is not a Number, as node.
console.log("throws", fThrow(1, 2), tryIt(() => fThrow(10n, 2)), tryIt(() => fThrow(Symbol("s"), 1)), fThrow("4", 1));
