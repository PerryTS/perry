// The value of `x++`, `x--`, `++x` and `--x` is a Number where a read of `x`
// is one: comparisons, arithmetic, bitwise operators, keys and conditions over
// it need no kind test. Where `x` may hold a BigInt, a string, a boolean,
// null, undefined or an object, ToNumeric decides, as before.
const show = (v: unknown): string =>
  typeof v === "bigint" ? `${v}n` : Object.is(v, -0) ? "-0" : typeof v === "string" ? JSON.stringify(v) : String(v);
const attempt = (f: () => unknown): string => {
  try {
    return show(f());
  } catch (e) {
    return (e as Error).constructor.name;
  }
};

const STARTS = [0, 1, 128, -3, NaN, 0.5, 2.5, -0, Infinity, 2 ** 53, 2 ** 53 + 2, 2 ** 31, -(2 ** 31)];
const LIMIT = 200;

// The loop shapes: `&&` with the update last, the update first, alone, a bare
// condition, and each relation. `n` bounds the runs that never end.
function chainWalk(prev: Int32Array, pos: number, depth: number): string {
  let cand = pos;
  let sum = 0;
  while (cand > 0 && depth-- > 0) {
    sum += cand;
    cand = prev[cand];
  }
  return `${sum} ${show(depth)} ${cand}`;
}
function first(depth: number): string {
  let n = 0;
  while (depth-- > 0 && n < LIMIT) n++;
  return `${n} ${show(depth)}`;
}
function atLeast(depth: number, c: number): string {
  let n = 0;
  while (depth-- >= c && n < LIMIT) n++;
  return `${n} ${show(depth)}`;
}
function notZero(depth: number): string {
  let n = 0;
  while (depth-- !== 0 && n < LIMIT) n++;
  return `${n} ${show(depth)}`;
}
function bare(depth: number): string {
  let n = 0;
  while (depth--) if (++n >= LIMIT) break;
  return `${n} ${show(depth)}`;
}
function up(depth: number, c: number): string {
  let n = 0;
  while (depth++ < c && n < LIMIT) n++;
  return `${n} ${show(depth)}`;
}
function prefixDown(depth: number): string {
  let n = 0;
  while (--depth > 0 && n < LIMIT) n++;
  return `${n} ${show(depth)}`;
}
function prefixUp(depth: number): string {
  let n = 0;
  do n++;
  while (++depth <= 3 && n < LIMIT);
  return `${n} ${show(depth)}`;
}
const prev = new Int32Array(300);
for (let i = 0; i < prev.length; i++) prev[i] = i - 1;
for (const s of STARTS) {
  console.log(
    "loops", show(s), "|", chainWalk(prev, 250, s), "|", first(s), "|", atLeast(s, 0), "|", atLeast(s, -2),
    "|", notZero(s), "|", bare(s), "|", up(s, 3), "|", prefixDown(s), "|", prefixUp(s),
  );
}

// Reentered: the counter goes on descending below the bound.
function reentered(start: number): string {
  let d = start;
  let n = 0;
  for (let k = 0; k < 4; k++) while (d-- > 0) n++;
  return `${n} ${show(d)}`;
}
console.log("reentered", reentered(3), reentered(2.5), reentered(NaN), reentered(-0));

// Each operator over a Number's update.
function ops(x: number): string {
  const out: unknown[] = [];
  out.push(x-- * 2, x);
  out.push(x++ + 1, x);
  out.push(--x - 0.5, x);
  out.push(++x / 3, x);
  out.push(x-- % 4, x);
  out.push(x-- & 7, x);
  out.push(x++ | 0, x);
  out.push(~x--, x);
  out.push(-x--, x);
  out.push(-x++, x);
  out.push(+x--, x);
  out.push(x-- >>> 1, x);
  out.push(x-- << 2, x);
  out.push(x-- + "a", x);
  out.push(x-- + x--, x);
  out.push(x-- - x++, x);
  out.push(x-- > x, x);
  out.push(x < x--, x);
  out.push(x++ == x, x);
  out.push(x-- === x, x);
  out.push(!x--, x);
  out.push(x-- ? "t" : "f", x);
  out.push(x-- || "zero", x);
  out.push(x-- ?? "nullish", x);
  out.push(typeof x--, x);
  out.push((x--).toFixed(1), x);
  out.push(`${x--}`, x);
  out.push(Math.abs(x--), x);
  out.push(Object.is(x--, x + 1), x);
  out.push([x--, x][0], { v: x++ }.v);
  return out.map(show).join(" ");
}
for (const s of STARTS) console.log("ops", show(s), ops(s));

// Keys, stores and arguments.
function sinks(start: number): string {
  let i = start;
  const plain: number[] = [];
  const f64 = new Float64Array(8);
  const u8 = new Uint8Array(8);
  const bag: Record<string, number> = {};
  while (i-- > 0) {
    plain.push(i);
    if (i < 8) {
      f64[i] = i--;
      u8[i & 7] = i++;
    }
    bag[i] = i;
  }
  const id = (v: unknown) => v;
  return [plain.join(), f64.join(), u8.join(), Object.keys(bag).join(), show(id(i--)), show(i)].join(" ");
}
console.log("sinks", sinks(6), sinks(3.5), sinks(NaN));

// Against an element read of the same binding, in range and past the end: the
// operands keep their order.
function reads(a: Int16Array, start: number): string {
  let x = start;
  let hits = "";
  for (let k = 0; k < 6; k++) {
    hits += x-- > a[x] ? "a" : "b";
    hits += a[x] < x-- ? "c" : "d";
    hits += a[x] === x++ ? "e" : "f";
    hits += --x >= a[x] ? "g" : "h";
    hits += show(x-- - a[x]) + "," + show(a[x] * ++x) + ";";
  }
  return `${hits} ${show(x)}`;
}
const table = Int16Array.from([0, 0, 1, 9, 3, 4, 2, 7]);
console.log("reads", reads(table, 9), reads(table, 7.5), reads(table, NaN));

// Module bindings and bindings a closure writes.
let moduleCount = 5;
let moduleHits = 0;
while (moduleCount-- > 0) moduleHits++;
console.log("module", moduleHits, moduleCount, moduleCount-- * 2, moduleCount);
function captured(start: number): string {
  let d = start;
  let n = 0;
  const drop = () => {
    d -= 2;
    return d-- > 0;
  };
  while (d-- > 0) {
    n++;
    if (n & 1) drop();
  }
  return `${n} ${show(d)} ${drop()} ${show(d)}`;
}
console.log("captured", captured(12), captured(7.5), captured(NaN));
function capturedOtherKind(start: number, other: unknown): string {
  let d: any = start;
  let n = 0;
  const set = () => {
    d = other;
  };
  while (n < 4) {
    n++;
    if (n === 2) set();
    if (!(d-- > 0)) break;
  }
  return `${n} ${show(d)}`;
}
for (const v of [3n, "2", null, undefined, true, { valueOf: () => 9 }, "no"]) {
  console.log("captured kind", typeof v, capturedOtherKind(5, v));
}
function capturedUndefined(on: boolean): string {
  let d: number | undefined;
  const set = () => {
    d = 2;
  };
  if (on) set();
  const v = (d as number)--;
  return `${show(v)} ${show(d)} ${v > 0}`;
}
console.log("captured undefined", capturedUndefined(false), capturedUndefined(true));

// Not a Number by proof: ToNumeric decides.
function anyLoop(x: any, c: any): string {
  let n = 0;
  while (x-- > c && n < 20) n++;
  return `${n} ${show(x)}`;
}
let calls = 0;
const counting = {
  valueOf() {
    calls++;
    return 3;
  },
};
const countingBig = {
  valueOf() {
    calls++;
    return 3n;
  },
};
for (const x of [4n, 0n, -1n, "5", "x", "", true, false, null, undefined, counting, countingBig, 2.5, Symbol.iterator]) {
  calls = 0;
  console.log(
    "any", typeof x,
    attempt(() => anyLoop(x, 0)),
    attempt(() => anyLoop(x, 0n)),
    attempt(() => { let b: any = x; return b-- * 2; }),
    attempt(() => { let b: any = x; return b-- * 2n; }),
    attempt(() => { let b: any = x; return --b & 7; }),
    attempt(() => { let b: any = x; return b++ & 7n; }),
    attempt(() => { let b: any = x; return b++ + 1; }),
    attempt(() => { let b: any = x; return b++ + 1n; }),
    attempt(() => { let b: any = x; return b-- + "a"; }),
    attempt(() => { let b: any = x, c: any = x; return b-- & c--; }),
    attempt(() => { let b: any = x, c: any = x; return --b ^ c++; }),
    attempt(() => { let b: any = x; return ~b--; }),
    attempt(() => { let b: any = x; return -b--; }),
    attempt(() => { let b: any = x; return +b--; }),
    attempt(() => { let b: any = x; return b-- ? "t" : "f"; }),
    attempt(() => { let b: any = x; const o = b--; return typeof o + typeof b; }),
    calls,
  );
}
// A BigInt local, never a parameter: the mixed operators throw.
function bigLocal(k: number): string {
  let b = BigInt(k);
  let n = 0;
  while (b-- > 0n) n++;
  return [
    n, show(b), attempt(() => { let c = BigInt(k); return (c-- as any) * 2; }),
    attempt(() => (b-- as any) & 1), show(b--), show(b), show(b-- * 2n), show(b++ & 7n),
  ].join(" ");
}
console.log("bigint", bigLocal(3), bigLocal(0));
// One binding, two kinds in turn.
function changes(k: number): string {
  let x: any = k;
  const out: unknown[] = [x-- > 0, x];
  x = "7";
  out.push(x-- > 6, x);
  x = 7n;
  out.push(x-- > 6, x, attempt(() => { let y = x; return y-- * 2; }));
  x = undefined;
  out.push(x-- > 6, x);
  return out.map(show).join(" ");
}
console.log("changes", changes(1), changes(0));
// A loop that starts on Numbers and meets another kind on the way.
function meets(xs: any[]): string {
  let left: any = 6;
  let seen = 0;
  for (let i = 0; i < xs.length; i++) {
    if (left-- > 2) seen++;
    if (xs[i] !== 0) left = xs[i];
  }
  return `${seen} ${show(left)}`;
}
console.log("meets", meets([0, 0, 0, 0, 0]), meets([0, "9", 0, 0]), meets([0, 9n, 0, 0]), meets([0, null, 0, undefined, 0]));

// Generators and async bodies keep the counter in their state.
function* gen(d: number): Generator<number> {
  while (d-- > 0) yield d * 2;
}
console.log("generator", [...gen(4)].join(), [...gen(1.5)].join(), [...gen(NaN)].length);
async function later(d: number): Promise<string> {
  let s = "";
  while (d-- > 0) s += await d;
  return s + show(d);
}
later(4).then((s) => later(0.5).then((t) => console.log("async", s, t)));
