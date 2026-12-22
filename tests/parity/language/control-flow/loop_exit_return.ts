// R-LOOP-EXIT: code after a loop without `break` runs only when the loop
// test is falsy; a loop left by `break` or by a falsy test reaches it.

// decodeHuffman shape: the test is never falsy, the loop ends by return.
function makeDecoder(bits: number[]) {
  let p = 0;
  function readBit(): number | null {
    const b = bits[p % bits.length];
    p++;
    return b;
  }
  function decodeHuffman(table: number[]) {
    let code = 0;
    let bit;
    while ((bit = readBit()) !== null) {
      code = (code << 1) | bit;
      if (code >= table.length || table[code] !== -1) return code % 17;
    }
    return null;
  }
  return decodeHuffman;
}
const dec = makeDecoder([1, 0, 1, 1, 0, 0, 1]);
const tbl = [-1, -1, 3, -1, 5, 6, -1, 8];
let s = 0;
for (let i = 0; i < 30; i++) s = (s * 7 + (dec(tbl) as number)) | 0;
console.log("huff", s);

// The same loop left by break: the rest runs.
function withBreak(xs: number[]) {
  let i = 0;
  while (true) {
    if (i >= xs.length) break;
    if (xs[i] < 0) return "neg";
    i++;
  }
  return "end:" + i;
}
console.log(withBreak([1, 2]), withBreak([1, -2]));

// Left by its test: counter, side effects in the test, a call in the test.
function byTest(n: number) {
  let i = 0;
  while (i++ < n) {
    if (i === 1000) return "big";
  }
  return "tested:" + i;
}
let calls = 0;
function more(k: number) {
  calls++;
  return k < 3;
}
function byCall() {
  let k = 0;
  while (more(k)) {
    k++;
    if (k > 99) return -1;
  }
  return k;
}
console.log(byTest(3), byCall(), calls);

// The test reads a variable a closure writes.
function byClosure() {
  let done = false;
  let steps = 0;
  const step = () => {
    steps++;
    if (steps === 4) done = true;
  };
  while (!done) {
    step();
    if (steps > 50) return "runaway";
  }
  return "closure:" + steps;
}
console.log(byClosure());

// The test reads a getter and an array length that the body shrinks.
const obj = {
  n: 3,
  get more() {
    return this.n-- > 0;
  },
};
function byGetter() {
  let c = 0;
  while (obj.more) {
    c++;
    if (c > 10) return "x";
  }
  return "getter:" + c;
}
function byLength(a: number[]) {
  let sum = 0;
  while (a.length) {
    sum += a.pop() as number;
    if (sum > 1e9) return -1;
  }
  return sum;
}
console.log(byGetter(), byLength([1, 2, 3, 4]));

// Labeled break and continue.
function labeled(m: number[][]) {
  let found = -1;
  outer: for (let i = 0; i < m.length; i++) {
    for (let j = 0; j < m[i].length; j++) {
      if (m[i][j] === 0) continue outer;
      if (m[i][j] < 0) {
        found = i * 10 + j;
        break outer;
      }
    }
  }
  return "lab:" + found;
}
function labeledInfinite(m: number[]) {
  let i = 0;
  scan: for (;;) {
    while (true) {
      i++;
      if (m[i % m.length] === 9) break scan;
      if (i > 5) continue scan;
    }
  }
  return "scan:" + i;
}
console.log(labeled([[1, 0, -1], [2, -3]]), labeled([[1]]), labeledInfinite([1, 2, 9]));

// do-while: left by its test, and one left only by return.
function doTest(n: number) {
  let i = 0;
  do {
    i += 2;
  } while (i < n);
  return "do:" + i;
}
function doReturn(xs: number[]) {
  let i = 0;
  do {
    if (xs[i] === 5) return "five@" + i;
    i++;
  } while (true);
  return "never";
}
console.log(doTest(7), doTest(0), doReturn([1, 5]));

// for without a test, and for-of / for-in with a return after.
function forever(xs: number[]) {
  for (let i = 0; ; i++) {
    if (xs[i] > 2) return xs[i];
  }
  return null;
}
function forOf(xs: number[]) {
  for (const x of xs) {
    if (x > 10) return "big";
  }
  return "forof:" + xs.length;
}
function forIn(o: Record<string, number>) {
  for (const k in o) {
    if (o[k] > 10) return k;
  }
  return "forin";
}
console.log(forever([1, 2, 3]), forOf([1, 2]), forOf([11]), forIn({ a: 1, b: 20 }), forIn({}));

// try/finally around the loop and inside it.
let fin = 0;
function tryLoop(n: number) {
  try {
    let i = 0;
    while (i < n) {
      try {
        if (i === 50) return "fifty";
      } finally {
        fin++;
      }
      i++;
    }
    return "try:" + i;
  } finally {
    fin += 10;
  }
}
function tryForever(xs: number[]) {
  let i = 0;
  try {
    while (true) {
      if (xs[i] === undefined) throw new Error("end");
      i++;
    }
  } catch (e) {
    return "caught:" + i;
  }
  return "unreached";
}
console.log(tryLoop(3), tryLoop(60), fin, tryForever([1, 2]));

// Generators and async functions.
function* gen(n: number) {
  let i = 0;
  while (i < n) yield i++;
  return "done";
}
function* genForever() {
  let i = 0;
  while (true) {
    if (i > 2) return "g:" + i;
    yield i++;
  }
  return "never";
}
const g = gen(2);
console.log(JSON.stringify([g.next(), g.next(), g.next()]), [...genForever()].join(","));
const gf = genForever();
console.log(JSON.stringify([gf.next(), gf.next(), gf.next(), gf.next()]));
async function asyncLoop(n: number) {
  let i = 0;
  while (i < n) {
    await null;
    i++;
  }
  return "async:" + i;
}
async function asyncForever() {
  let i = 0;
  while (true) {
    await null;
    if (++i === 3) return "af:" + i;
  }
  return "never";
}
asyncLoop(2).then(console.log);
asyncForever().then(console.log);

// A switch inside the loop: its own break stays in the switch.
function sw(xs: number[]) {
  let i = 0;
  while (i < xs.length) {
    switch (xs[i]) {
      case 1:
        break;
      case 9:
        return "nine";
    }
    i++;
  }
  return "sw:" + i;
}
console.log(sw([1, 1]), sw([1, 9]));
