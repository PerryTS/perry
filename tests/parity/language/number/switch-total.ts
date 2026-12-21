// R-SWITCH-TOTAL: a function that ends in a `switch` without `default`
// returns `undefined` only when the discriminant is strictly equal to no
// case value (ECMA-262 14.12.2, 7.2.15, 10.2.1.4).

function show(label: string, v: any): void {
  const t = typeof v === "number" ? (Object.is(v, -0) ? "-0" : String(v)) : String(v);
  console.log(label + " " + typeof v + " " + t);
}

// 1. The total switch over a String field; the result times an integer is
// a loop start and an element key.
function channels(ct: any): number {
  switch (ct.kind) {
    case "grayscale":
    case "indexed":
      return 1;
    case "grayscaleAlpha":
      return 2;
    case "rgb":
      return 3;
    case "rgba":
      return 4;
  }
}
class Image {
  depth: number;
  ct: any;
  constructor(depth: number, ct: any) {
    this.depth = depth;
    this.ct = ct;
  }
  bytesPerChannel(): number {
    return this.depth === 16 ? 2 : 1;
  }
  bpp(): number {
    return this.bytesPerChannel() * channels(this.ct);
  }
}
function filterSum(img: Image, data: Uint8Array): number {
  const bpp = img.bpp();
  let s = data[bpp];
  for (let i = bpp; i < data.length; i++) s += data[i] - data[i - bpp];
  return s * 100 + bpp;
}
const row = new Uint8Array(40);
for (let i = 0; i < row.length; i++) row[i] = (i * 37 + 11) & 255;
for (const kind of ["grayscale", "indexed", "grayscaleAlpha", "rgb", "rgba"]) {
  show("sum8 " + kind, filterSum(new Image(8, { kind }), row));
  show("sum16 " + kind, filterSum(new Image(16, { kind }), row));
}

// 2. One function, three callers: (a) every value matches a case, (b) a
// value that matches none, (c) an object and a value nothing is known of.
function sel(k: any): any {
  switch (k) {
    case "one":
      return 1;
    case "two":
      return 2;
    case "three":
      return 3;
  }
}
function callerA(): void {
  let s = 0;
  for (const k of ["one", "two", "three", "two"]) s += sel(k) * 3;
  show("a", s);
  show("a.one", sel("one") * 2);
}
function callerB(): void {
  show("b.str", sel("four"));
  show("b.str*", sel("four") * 2);
  show("b.num", sel(1));
  show("b.undef", sel(undefined));
  show("b.null", sel(null));
  show("b.bool", sel(true));
  show("b.empty", sel(""));
  show("b.prefix", sel("on"));
  show("b.longer", sel("one "));
}
function callerC(): void {
  show("c.obj", sel({ toString: () => "one" }));
  show("c.boxed", sel(new String("one")));
  show("c.arr", sel(["one"]));
  const parsed = JSON.parse('["two", "five", 2, null]');
  for (const v of parsed) show("c.parsed", sel(v));
  show("c.concat", sel("t" + "wo"));
  show("c.concat2", sel("tw" + String(parsed.length)));
}
callerA();
callerB();
callerC();
callerA();

// 3. Case results that are no small integer, each multiplied.
function odd(k: any): any {
  switch (k) {
    case "half":
      return 1.5;
    case "negzero":
      return -0;
    case "nan":
      return NaN;
    case "p31":
      return 2147483648;
    case "p53":
      return 9007199254740992;
    case "p53p2":
      return 9007199254740994;
    case "int":
      return 7;
  }
}
for (const k of ["half", "negzero", "nan", "p31", "p53", "p53p2", "int", "none"]) {
  show("odd " + k, odd(k));
  show("odd*3 " + k, odd(k) * 3);
  show("odd*1 " + k, odd(k) * 1);
  show("odd+1 " + k, odd(k) + 1);
  console.log("odd is-0 " + k + " " + Object.is(odd(k), -0) + " " + Object.is(odd(k) * 1, -0));
}

// 4. The other factor is a field stored once with 1.5.
class Scale {
  f: number;
  constructor() {
    this.f = 2;
  }
}
const scale = new Scale();
function scaled(k: any): any {
  return scale.f * sel(k);
}
show("scaled", scaled("two"));
function bump(s: Scale): void {
  s.f = 1.5;
}
bump(scale);
show("scaled", scaled("three"));
show("scaled", scaled("zero"));

// 5. Boolean, null and undefined case values.
function prim(v: any): any {
  switch (v) {
    case true:
      return 1;
    case null:
      return 2;
    case undefined:
      return 3;
    case "s":
      return 4;
  }
}
for (const v of [true, null, undefined, "s", false, 0, "", "S", NaN, {}]) show("prim", prim(v));
function primT(): number {
  return prim(true) + prim(null) + prim(undefined) + prim("s");
}
show("primT", primT());

// 6. A module binding and a captured local as the discriminant; the
// function also returns its parameter.
let mode: any = "gray";
function byMode(o: any): any {
  if (o) return o;
  switch (mode) {
    case "gray":
      return 1;
    case "rgb":
      return 3;
  }
}
show("mode", byMode(0));
show("mode", byMode("given"));
mode = "rgb";
show("mode", byMode(0) * 2);
function setMode(m: any): void {
  mode = m;
}
setMode("cmyk");
show("mode", byMode(0));
show("mode", byMode(null) * 2);
function maker(kind: any): (o: any) => any {
  return (o: any): any => {
    if (o) return o;
    switch (kind) {
      case "gray":
        return 1;
      case "rgb":
        return 3;
    }
  };
}
const mGray = maker("gray");
const mRgb = maker("rgb");
const mNone = maker("cmyk");
const mObj = maker({ kind: "gray" });
show("maker", mGray(0) * 2);
show("maker", mRgb(0) * 2);
show("maker", mNone(0));
show("maker", mObj(0));
show("maker", mNone("given"));

// 7. A method and a constructor that end in the switch.
class Shape {
  kind: any;
  sides: number;
  constructor(kind: any) {
    this.kind = kind;
    this.sides = 0;
    switch (kind) {
      case "tri":
        this.sides = 3;
        return;
      case "quad":
        this.sides = 4;
        return;
      case "odd":
        return { kind: "replaced", sides: -1, corners: () => -2 } as any;
    }
  }
  corners(): any {
    switch (this.kind) {
      case "tri":
        return 3;
      case "quad":
        return 4;
    }
  }
}
for (const k of ["tri", "quad", "odd", "circle"]) {
  const s = new Shape(k);
  show("shape " + k + " " + s.kind + " " + s.sides, s.corners());
  show("shape*2 " + k, s.corners() * 2);
}

// 8. A getter that gives a new value at each read: read once per call.
class Turn {
  n = 0;
  get kind(): string {
    return ["a", "b", "zz"][this.n++ % 3];
  }
}
function turn(t: Turn): any {
  switch (t.kind) {
    case "a":
      return 1;
    case "b":
      return 2;
  }
}
const turns = new Turn();
for (let i = 0; i < 7; i++) show("turn", turn(turns));
console.log("turn reads " + turns.n);

// 9. Switches the rule leaves alone: the matched call may still complete.
function withBreak(k: any, n: number): any {
  switch (k) {
    case "a":
      if (n > 1) break;
      return 1;
    case "b":
      return 2;
  }
}
function fallsOut(k: any, n: number): any {
  switch (k) {
    case "a":
      return 1;
    case "b":
      if (n > 1) return 2;
  }
}
function numberCase(k: any): any {
  switch (k) {
    case "a":
      return 1;
    case 2:
      return 2;
    case -0:
      return 3;
  }
}
function computedCase(k: any, n: number): any {
  switch (k) {
    case "a":
      return 1;
    case String(n):
      return 2;
  }
}
function labeledBreak(k: any, n: number): any {
  out: {
    switch (k) {
      case "a":
        if (n > 1) break out;
        return 1;
      case "b":
        return 2;
    }
  }
}
function labeledContinue(k: any, n: number): any {
  lp: for (let i = 0; i < 2; i++) {
    switch (k) {
      case "a":
        if (n > 1) continue lp;
        return 1;
      case "b":
        return 2;
    }
  }
}
let finallyRuns = 0;
function returnUnderFinally(k: any, n: number): any {
  switch (k) {
    case "a":
      try {
        return 1;
      } finally {
        finallyRuns += n;
      }
    case "b":
      return 2;
  }
}
function finallyOverrides(k: any, n: number): any {
  lp: for (let i = 0; i < 1; i++) {
    switch (k) {
      case "a":
        try {
          return 1;
        } finally {
          if (n > 1) continue lp;
        }
      case "b":
        return 2;
    }
  }
}
function finallyAfter(k: any, n: number): any {
  try {
    switch (k) {
      case "a":
        if (n > 1) throw new Error("thrown");
        return 1;
      case "b":
        return 2;
    }
  } catch (e) {
    finallyRuns += 100;
  } finally {
    finallyRuns += 1000;
  }
}
function innerLoopBreak(k: any, n: number): any {
  switch (k) {
    case "a":
      for (let i = 0; i < n; i++) {
        if (i > 2) break;
      }
      return 1;
    case "b":
      try {
        if (n > 1) throw new Error("x");
      } finally {
        return 2;
      }
  }
}
const leftAlone: [string, (k: any, n: number) => any][] = [
  ["withBreak", withBreak],
  ["fallsOut", fallsOut],
  ["numberCase", numberCase as any],
  ["computedCase", computedCase],
  ["labeledBreak", labeledBreak],
  ["labeledContinue", labeledContinue],
  ["returnUnderFinally", returnUnderFinally],
  ["finallyOverrides", finallyOverrides],
  ["finallyAfter", finallyAfter],
  ["innerLoopBreak", innerLoopBreak],
];
for (const [name, f] of leftAlone) {
  for (const k of ["a", "b", "c", 2, 0, "5"]) {
    show(name + " " + String(k) + " 1", f(k, 1));
    show(name + " " + String(k) + " 5", f(k, 5) * 2);
  }
}
show("direct withBreak", withBreak("a", 5) * 2);
show("direct fallsOut", fallsOut("b", 1) * 2);
show("direct numberCase", numberCase(0) * 2);
show("direct labeledBreak", labeledBreak("a", 5) * 2);
show("direct labeledContinue", labeledContinue("a", 5) * 2);
show("direct returnUnderFinally", returnUnderFinally("a", 5) * 2);
show("direct finallyOverrides", finallyOverrides("a", 5) * 2);
show("direct finallyAfter", finallyAfter("a", 5) * 2);
show("direct innerLoopBreak", innerLoopBreak("a", 5) * 2);
console.log("finallyRuns " + finallyRuns);

// 10. A generator and an async function with the same body.
function* gen(k: any): Generator<number, any, void> {
  yield 10;
  switch (k) {
    case "a":
      return 1;
    case "b":
      return 2;
  }
}
for (const k of ["a", "b", "c"]) {
  const it = gen(k);
  const first = it.next();
  const last = it.next();
  show("gen " + k + " " + first.value + " " + last.done, last.value);
  show("gen*2 " + k, last.value * 2);
}
async function asyncSel(k: any): Promise<any> {
  switch (k) {
    case "a":
      return 1;
    case "b":
      return 2;
  }
}
async function asyncAwaits(k: any): Promise<any> {
  const v = await Promise.resolve(k);
  switch (v) {
    case "a":
      return 1;
    case "b":
      return 2;
  }
}
async function main(): Promise<void> {
  for (const k of ["a", "b", "c", 1]) {
    show("async " + String(k), await asyncSel(k));
    show("async*2 " + String(k), (await asyncSel(k)) * 2);
    show("asyncAwaits " + String(k), await asyncAwaits(k));
    show("asyncAwaits*2 " + String(k), (await asyncAwaits(k)) * 2);
  }
  show("async a only", (await asyncSel("a")) + (await asyncSel("b")));
}
main().then(() => console.log("done"));
