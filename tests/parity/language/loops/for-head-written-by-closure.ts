// Every iteration of `for (let j = ...)` has its own `j`. The closures of an
// iteration, the body after them and the copy made for the next iteration
// (after the body, before the update) all see that one binding
// (ECMA-262 14.7.4.4 CreatePerIterationEnvironment).

type Row = (string | number | undefined)[];
type Kept = (() => string | number | undefined)[];

function show(label: string, o: Row, kept: Kept): void {
  console.log(label + ": " + o.join() + " | " + kept.map((f) => f()).join());
}

function writes(): void {
  let o: Row = [];
  let kept: Kept = [];
  for (let j = 0; j < 6; j++) {
    const b = () => { j += 1; };
    b();
    o.push(j);
    kept.push(() => j);
  }
  show("before the read", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 6; j++) {
    const b = () => { j += 1; };
    o.push(j);
    b();
    kept.push(() => j);
  }
  show("after the read", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 6; j++) {
    [1].forEach(() => { j += 1; });
    o.push(j);
  }
  show("in a callback", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 6; j++) {
    const skip = () => { j = 4; };
    if (j === 1) skip();
    o.push(j);
  }
  show("sometimes", o, kept);

  o = []; kept = [];
  for (let j = 0; (() => { j += 1; return j < 8; })(); j++) o.push(j);
  show("in the test", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 8; (() => { j += 2; })()) o.push(j);
  show("in the update", o, kept);

  o = []; kept = [];
  for (let j = 0, w = () => { j += 10; return j; }; j < 3; j++) o.push(j, w());
  show("by a closure of the head", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 7; j++) {
    kept.push(() => j);
    j += 1;
    o.push(j);
  }
  show("by the body after a capture", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 4; kept.push(() => j), j++) o.push(j);
  show("by the update after a capture", o, kept);

  o = []; kept = [];
  for (let j = 0; kept.push(() => j), j < 4; j++) {
    o.push(j);
    j += 1;
  }
  show("by the body after a capture in the test", o, kept);
}

function keptAcrossIterations(): void {
  const o: Row = [];
  const kept: Kept = [];
  let last: (() => number) | null = null;
  for (let j = 0; j < 4; j++) {
    if (last) o.push(last());
    last = () => { j += 10; return j; };
    o.push(j);
    kept.push(() => j);
  }
  show("called one iteration later", o, kept);
}

function heads(): void {
  let o: Row = [];
  let kept: Kept = [];
  for (let i = 0, k = 10; i < 6; i++, k--) {
    const b = () => { i += 1; k -= 2; };
    b();
    kept.push(() => i * 100 + k);
    o.push(i, k);
  }
  show("two counters", o, kept);

  o = []; kept = [];
  for (let i = 0, k = 10; i < 4; i++, k--) {
    const b = () => { k -= 2; };
    b();
    kept.push(() => k);
    o.push(i, k);
  }
  show("the second counter", o, kept);

  o = []; kept = [];
  for (let [a, b] = [0, 9]; a < b; a++, b--) {
    kept.push(() => a * 100 + b);
    const w = () => { a += 1; };
    w();
    o.push(a, b);
  }
  show("destructured", o, kept);

  o = []; kept = [];
  for (let { a } = { a: 0 }; a < 4; a++) {
    kept.push(() => a);
    o.push(a);
  }
  show("destructured, only read", o, kept);

  o = []; kept = [];
  for (let s: number[] = [1, 2, 3]; s.length > 0; s.pop()) {
    const b = () => { s = [7, 8]; };
    if (s.length === 3 && o.length === 0) b();
    s.push(5);
    s.unshift(4);
    s.splice(0, 1);
    o.push(s.join("+"));
    kept.push(() => s.length);
    s.shift();
  }
  show("an array", o, kept);

  o = []; kept = [];
  for (var v = 0; v < 6; v++) {
    const b = () => { v += 1; };
    b();
    kept.push(() => v);
    o.push(v);
  }
  show("var is one binding", o, kept);

  o = []; kept = [];
  for (let x of [1, 2, 3]) {
    const b = () => { x += 10; };
    b();
    kept.push(() => x);
    o.push(x);
  }
  show("for-of", o, kept);

  o = []; kept = [];
  for (let x in { a: 1, b: 2 }) {
    const b = () => { x += "x"; };
    b();
    kept.push(() => x);
    o.push(x);
  }
  show("for-in", o, kept);
}

function jumps(): void {
  let o: Row = [];
  let kept: Kept = [];
  for (let j = 0; j < 9; j++) {
    const b = () => { j += 1; };
    kept.push(() => j);
    if (j === 2) { b(); continue; }
    o.push(j);
  }
  show("continue", o, kept);

  o = []; kept = [];
  outer: for (let j = 0, z = 5; j < 9; j++, z++) {
    const b = () => { j += 2; z += 1; };
    kept.push(() => j * 100 + z);
    for (let q = 0; q < 3; q++) {
      if (q === 1) { b(); continue outer; }
      o.push(j * 10 + q);
    }
  }
  show("continue outer", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 9; j++) {
    const b = () => { j += 1; };
    b();
    kept.push(() => j);
    if (j > 3) break;
    o.push(j);
  }
  show("break", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 7; j++) {
    const b = () => { j += 1; };
    kept.push(() => j);
    try {
      if (j === 2) continue;
      o.push(j);
    } finally {
      b();
    }
  }
  show("continue through finally", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 4; j++) {
    for (let q = 0; q < 4; q++) {
      const b = () => { q += 1; j += q === 3 ? 1 : 0; };
      b();
      kept.push(() => j * 10 + q);
      o.push(j * 10 + q);
    }
  }
  show("nested", o, kept);
}

// The counter is an index after the write: nothing known about it before the
// call holds after it.
function indexes(): void {
  const a = [10, 11, 12, 13];
  let o: Row = [];
  for (let j = 0; j < a.length; j++) {
    const b = () => { j += 1; };
    b();
    o.push(a[j]);
  }
  show("index", o, []);

  o = [];
  for (let j = 0; j < a.length; j++) {
    const b = () => { j += 5; };
    b();
    o.push(a[j]);
  }
  show("index past the end", o, []);

  o = [];
  for (let j = 0; j < a.length; j++) {
    const b = () => { if (o.length === 0) j -= 1; };
    b();
    o.push(a[j]);
  }
  show("index before the start", o, []);

  const t = new Uint8Array([1, 2, 3, 4, 5]);
  o = [];
  for (let j = 0; j < t.length; j++) {
    const b = () => { j += 1; };
    b();
    o.push(t[j]);
    t[j] = 9;
  }
  show("typed array", o, [() => t.join("+")]);

  o = [];
  for (let j = 0; j < 4; j++) {
    const b = () => { j += 0.5; };
    b();
    o.push(j, a[j]);
  }
  show("a fraction", o, []);
}

function* generator(): Generator<number> {
  const o: Row = [];
  const kept: Kept = [];
  for (let j = 0; j < 6; j++) {
    const b = () => { j += 1; };
    yield j;
    b();
    yield j;
    o.push(j);
    kept.push(() => j);
  }
  show("generator", o, kept);
}

async function suspended(): Promise<void> {
  let o: Row = [];
  let kept: Kept = [];
  for (let j = 0; j < 6; j++) {
    const b = () => { j += 1; };
    b();
    await 0;
    o.push(j);
    kept.push(() => j);
  }
  show("await after the write", o, kept);

  o = []; kept = [];
  for (let i = 0, k = 10; i < 6; i++, k--) {
    const b = () => { i += 1; k -= 2; };
    await 0;
    b();
    kept.push(() => i * 100 + k);
    await 0;
    o.push(i, k);
  }
  show("two counters and await", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 7; j++) {
    kept.push(() => j);
    await 0;
    j += 1;
    o.push(j);
  }
  show("body write after await", o, kept);

  o = []; kept = [];
  for (let j = 0; j < 6; j++) {
    const b = () => { j += 1; };
    b();
    kept.push(() => j);
    o.push(j);
  }
  show("async without await in the loop", o, kept);

  // A labelled loop is the same loop: one binding per iteration.
  o = []; kept = [];
  outer: for (let j = 0; j < 9; j++) {
    const b = () => { j += 2; };
    kept.push(() => j);
    for (let q = 0; q < 3; q++) {
      if (q === 1) { b(); continue outer; }
      o.push(j * 10 + q);
    }
  }
  show("async labelled", o, kept);

  o = []; kept = [];
  outer: for (let j = 0; j < 9; j++) {
    const b = () => { j += 2; };
    kept.push(() => j);
    await 0;
    b();
    o.push(j);
    continue outer;
  }
  show("async labelled with await", o, kept);
}

for (let j = 0; j < 6; j++) {
  const b = () => { j += 1; };
  b();
  console.log("module: " + j);
}

class Loops {
  run(): void {
    const o: Row = [];
    for (let j = 0; j < 6; j++) {
      const b = () => { j += 1; };
      b();
      o.push(j);
    }
    show("method", o, []);
  }
}

// An array captured by a class and replaced later: `push` and `pop` act on
// the array the binding holds now.
function classCapture(): void {
  let a: number[] = [1];
  class C {
    add(): number { a.push(2); return a.length; }
  }
  a = [5];
  const c = new C();
  c.add();
  console.log("class capture: " + a.join() + " " + a.pop() + " " + c.add());
}

writes();
keptAcrossIterations();
heads();
jumps();
indexes();
console.log("yields: " + [...generator()].join());
new Loops().run();
classCapture();
suspended();
