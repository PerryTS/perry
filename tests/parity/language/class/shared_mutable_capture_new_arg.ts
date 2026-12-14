// A local that a class captures and that is written after the capture is
// shared through a one-element cell. Passing it to `new` inside a member must
// pass its value, not the cell (AWFY DeltaBlue / Json).

function counter() {
  let n = 1;
  class Box {
    v: any;
    constructor(v: any) { this.v = v; }
  }
  class Maker {
    make() { n++; return new Box(n).v; }
  }
  return new Maker().make();
}
console.log(counter());

function hoisted() {
  class Parser {
    input: any;
    constructor(s: any) { this.input = s; }
    first() { return this.input.substring(0, 1); }
  }
  class Bench {
    run() { return new Parser(TEXT).first(); }
  }
  var TEXT = "xyz";
  return new Bench().run();
}
console.log(hoisted());

function capturingCallee() {
  var REQUIRED: any;
  var tag = "t";
  class Sym {
    h: number;
    constructor(h: number) { this.h = h; }
    customHash() { return this.h; }
  }
  class Constraint {
    s: any; w: any;
    constructor(a: any, b: any, s: any, w: any) { this.s = s.customHash() + tag; this.w = w; }
  }
  class Test {
    run(a: any) { return new Constraint(a, a, REQUIRED, { r: REQUIRED }); }
  }
  REQUIRED = new Sym(1);
  const c = new Test().run(0);
  return c.s + " " + (c.w.r === REQUIRED);
}
console.log(capturingCallee());
