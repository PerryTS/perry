// A binding whose Array a callee grew (the push moves the storage) reads the
// live length and elements on every later read, keeps its identity, and so
// does every other holder of the same Array: an alias, a heap field, Map, Set
// and WeakMap keys, and a captured or reassigned binding.
function mark(out: number[], n: number): void {
  for (let i = 0; i < n; i++) out.push(i * 3);
}
function markObjects(out: { k: number }[], n: number): void {
  for (let i = 0; i < n; i++) out.push({ k: i });
}

// (a) Grown through a parameter, then read in the caller's loops.
function grownInCaller(n: number): number {
  const a: number[] = [];
  const flags: number[] = [];
  mark(a, n);
  mark(flags, 7);
  let s = 0;
  for (let r = 0; r < 3; r++) {
    for (let i = 0; i < a.length; i++) s += a[i];
    for (const v of a) s += v;
    for (const f of flags) s -= f;
  }
  return s + a.length * 1000 + flags.length;
}

function objectsInCaller(): number {
  const a: { k: number }[] = [{ k: -1 }];
  markObjects(a, 70);
  let s = 0;
  for (let r = 0; r < 2; r++) {
    for (const o of a) s += o.k;
  }
  return s + a.length;
}

// The parameter itself is the stale binding: grown by a callee, read here.
function readParam(a: number[]): number {
  mark(a, 33);
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i];
  return s + a.length;
}

// (b) Identity across the heal.
function identity(): string {
  const a: number[] = [1];
  const alias = a;
  const holder = { arr: a };
  const m = new Map<number[], string>();
  m.set(a, "m");
  const s = new Set<number[]>([a]);
  const w = new WeakMap<object, string>();
  w.set(a, "w");
  mark(a, 50);
  let n = 0;
  for (let i = 0; i < a.length; i++) n += a[i];
  m.set(a, "m2");
  s.add(a);
  w.set(alias, "w2");
  const out = [
    a === alias,
    a === holder.arr,
    alias === holder.arr,
    m.get(a),
    m.get(alias),
    m.size,
    s.has(a),
    s.has(holder.arr),
    s.size,
    w.get(a),
    w.get(holder.arr),
    n,
    alias.length,
    holder.arr.length,
  ];
  return out.join(",");
}

// (d) A captured binding, and one a closure reassigns.
function captured(): number {
  const a: number[] = [];
  const read = (): number => {
    let s = 0;
    for (let i = 0; i < a.length; i++) s += a[i];
    return s;
  };
  mark(a, 40);
  const first = read();
  mark(a, 40);
  return first + read() + a.length;
}

function reassigned(): number {
  let a: number[] = [];
  const swap = (): void => {
    a = [100, 200];
  };
  mark(a, 30);
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i];
  swap();
  mark(a, 20);
  for (let i = 0; i < a.length; i++) s += a[i];
  return s + a.length;
}

console.log(grownInCaller(229), grownInCaller(0), grownInCaller(17));
console.log(objectsInCaller());
console.log(readParam([]), readParam([5, 6]));
console.log(identity());
console.log(captured(), reassigned());
