// A nested function's own declarations (`var`, top-level `let`/`const`,
// parameters, inner function declarations) are its bindings: they never
// share storage with the enclosing function's binding of the same name.
// Every case also checks that a real capture of the same name still sees
// the live value.

function ownVar(n: number): string {
  var acc = 0;
  function inner(k: number) {
    var i;
    for (i = 0; i < k; i++) acc += i;
    var sample = 7;
    return sample;
  }
  var i, j;
  var out: number[] = [];
  for (j = 0; j < n; j++) {
    i = 100 + j;
    var sample = j;
    inner(3);
    out.push(acc + i + sample);
  }
  return out.join(",");
}
console.log("ownVar", ownVar(4));

function ownLetAndParam(n: number): string {
  var i = 1, sample = 2;
  const f = (sample: number) => {
    let i = sample * 10;
    i++;
    return i;
  };
  var r: number[] = [];
  for (var k = 0; k < n; k++) {
    i += k;
    sample += 2 * k;
    r.push(f(k), i, sample);
  }
  return r.join(",");
}
console.log("ownLetAndParam", ownLetAndParam(4));

// Three levels: the middle function declares `x`; the innermost reads the
// middle one, never the outer one.
function threeLevels(): string {
  var x = "outer";
  var log: string[] = [];
  function middle() {
    var x = "middle";
    function innermost() {
      x = x + "!";
      return x;
    }
    log.push(innermost(), innermost());
    return x;
  }
  log.push(middle());
  x = "outer2";
  log.push(middle(), x);
  return log.join(" ");
}
console.log("threeLevels", threeLevels());

// Mixed: one closure captures `i` (live), a sibling declares its own `i`.
function mixed(): string {
  var i = 0;
  const reader = () => i;
  function own() {
    var i = 50;
    i += 1;
    return i;
  }
  var r: number[] = [];
  for (var k = 0; k < 4; k++) {
    i = k * 3;
    r.push(reader(), own());
  }
  i = 99;
  r.push(reader());
  return r.join(",");
}
console.log("mixed", mixed());

// A parameter default reads the OUTER binding even when the body declares a
// `var` of the same name.
function defaults(): string {
  var v = "outer";
  function g(a = v) {
    var v = "body";
    return a + "/" + v;
  }
  var first = g();
  v = "changed";
  return first + " " + g() + " " + g("arg");
}
console.log("defaults", defaults());

// `arguments` and direct eval inside a closure that declares its own name.
function withArgsEval(): string {
  var i = 1;
  function h(a: number, b: number) {
    var i = arguments.length + a + b;
    return i + ":" + eval("i");
  }
  function readsOuter() {
    return eval("i");
  }
  var r: string[] = [];
  for (var k = 0; k < 3; k++) {
    i = k + 10;
    r.push(h(k, 1), String(readsOuter()));
  }
  return r.join(",");
}
console.log("withArgsEval", withArgsEval());

// A block-level `let` in the closure shadows only inside its block: the
// reads outside it are the outer binding (a real capture).
function blockShadow(): string {
  var t = 1;
  const f = () => {
    var seen = t;
    {
      let t = 500;
      seen += t;
    }
    return seen + t;
  };
  var r: number[] = [];
  for (var k = 0; k < 3; k++) {
    t = k;
    r.push(f());
  }
  return r.join(",");
}
console.log("blockShadow", blockShadow());

// A nested function declaration named like the outer binding.
function fnDeclName(): string {
  var helper = 3;
  function wrap() {
    function helper() {
      return 4;
    }
    return helper();
  }
  var r: number[] = [];
  for (var k = 0; k < 3; k++) {
    helper += k;
    r.push(wrap(), helper);
  }
  return r.join(",");
}
console.log("fnDeclName", fnDeclName());

// Class methods and constructor declaring their own names.
function classOwn(): string {
  var count = 0;
  var name = "o";
  class C {
    tag: string;
    constructor(name: string) {
      var count = name.length;
      this.tag = name + count;
    }
    bump() {
      var name = "m";
      count++;
      return name + count;
    }
  }
  var c = new C("abc");
  var r = [c.tag, c.bump(), c.bump()];
  name = name + count;
  r.push(name);
  return r.join(",");
}
console.log("classOwn", classOwn());

// 8x8 copy loop shape (jpeg-js buildComponentData + quantizeAndInverse).
function copyShape(): number {
  function quantize(out: number[]) {
    var i;
    for (i = 0; i < 64; ++i) {
      var sample = (i * 7) & 255;
      out[i] = sample;
    }
  }
  var r = new Array(64).fill(0);
  var lines: number[][] = [];
  var i, j;
  for (j = 0; j < 8; j++) lines.push(new Array(16).fill(0));
  var total = 0;
  for (var blockCol = 0; blockCol < 2; blockCol++) {
    quantize(r);
    var offset = 0, sample = blockCol << 3;
    for (j = 0; j < 8; j++) {
      var line = lines[j];
      for (i = 0; i < 8; i++) line[sample + i] = r[offset++];
    }
  }
  for (j = 0; j < 8; j++) for (i = 0; i < 16; i++) total = (total * 31 + lines[j][i]) | 0;
  return total;
}
console.log("copyShape", copyShape());
