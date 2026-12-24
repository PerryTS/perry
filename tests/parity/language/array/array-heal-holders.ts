// Every kind of holder of an Array a callee grew (push, splice and unshift
// move the storage): a module const and let, a boxed binding, a closure
// capture, an object field, a class field read through `this`, a local and a
// parameter. Each reads the live length and elements, writes, and passes the
// Array on, before and after a collection; a reassigned holder keeps its new
// Array, frozen/sealed holders and an accessor field keep their semantics,
// and identity (===, Map/Set/WeakMap keys) holds through healed and stale
// holders alike.
function grow(out: number[], n: number): void {
  for (let i = 0; i < n; i++) out.push(i * 3);
}
function growSplice(out: number[], n: number): void {
  for (let i = 0; i < n; i++) out.splice(out.length, 0, i + 1);
}
function growUnshift(out: number[], n: number): void {
  for (let i = 0; i < n; i++) out.unshift(i);
}
function peek(arr: number[]): number {
  return arr[1] + arr.length;
}
function sum(arr: number[]): number {
  let s = 0;
  for (let i = 0; i < arr.length; i++) s += arr[i];
  return s;
}
// Allocation pressure: enough young garbage for collections between the
// growth and the next use.
function churn(): number {
  let keep = 0;
  for (let i = 0; i < 200000; i++) {
    const o = { v: i, w: [i] };
    keep += o.w.length;
  }
  return keep;
}

function use(label: string, read: () => number[], write: (i: number, v: number) => void): string {
  const a = read();
  let s = 0;
  for (let r = 0; r < 3; r++) {
    for (let i = 0; i < a.length; i++) s += a[i];
    s += read().length + read()[2];
  }
  write(0, 7);
  write(read().length - 1, 9);
  s += peek(read()) + sum(read());
  return label + ":" + s + ":" + read().length + ":" + read()[0] + ":" + read()[read().length - 1];
}

// Module holders.
const moduleConst: number[] = [1, 2, 3];
let moduleLet: number[] = [4, 5, 6];

function moduleHolders(): string {
  grow(moduleConst, 70);
  let s = moduleConst.length + moduleConst[5];
  for (let i = 0; i < moduleConst.length; i++) s += moduleConst[i];
  moduleConst[0] = 11;
  s += peek(moduleConst);
  churn();
  s += moduleConst.length + moduleConst[69] + sum(moduleConst);
  growSplice(moduleLet, 40);
  s += moduleLet.length + moduleLet[40];
  moduleLet[1] = 12;
  s += peek(moduleLet);
  growUnshift(moduleLet, 30);
  churn();
  s += moduleLet.length + moduleLet[0] + sum(moduleLet);
  const before = moduleLet;
  moduleLet = [100, 200];
  grow(moduleLet, 3);
  s += moduleLet.length + moduleLet[1] + before.length;
  return "module:" + s;
}

// A boxed binding (a closure assigns it) and a capture (a closure reads and
// writes it).
function boxedAndCaptured(): string {
  let boxed: number[] = [1];
  const swap = (): void => {
    boxed = [2, 3, 4];
  };
  grow(boxed, 50);
  let s = boxed.length + boxed[7] + sum(boxed);
  boxed[3] = 5;
  s += peek(boxed);
  churn();
  s += boxed.length + boxed[49];
  swap();
  grow(boxed, 40);
  s += boxed.length + boxed[2] + sum(boxed);

  const cap: number[] = [];
  const readCap = (): number => cap.length + cap[4] + peek(cap);
  const writeCap = (v: number): void => {
    cap[3] = v;
  };
  grow(cap, 60);
  s += readCap();
  writeCap(8);
  churn();
  s += readCap() + cap[3];
  growUnshift(cap, 10);
  s += readCap();
  return "boxed:" + s;
}

// Object and class fields.
class Bag {
  items: number[];
  constructor() {
    this.items = [9];
  }
  grow(n: number): void {
    grow(this.items, n);
  }
  total(): number {
    let s = this.items.length + this.items[1];
    for (let i = 0; i < this.items.length; i++) s += this.items[i];
    this.items[2] = 6;
    return s + peek(this.items) + this.items[2];
  }
}

function fields(): string {
  const o = { items: [1, 2] as number[] };
  grow(o.items, 80);
  let s = o.items.length + o.items[10] + sum(o.items);
  o.items[4] = 3;
  s += peek(o.items) + o.items[4];
  churn();
  s += o.items.length + o.items[79];
  growSplice(o.items, 20);
  s += o.items.length + o.items[o.items.length - 1];

  const bag = new Bag();
  bag.grow(70);
  s += bag.total();
  churn();
  bag.grow(30);
  s += bag.total();

  // The field reassigned between the growth and the read.
  const r = { items: [1] as number[] };
  const old = r.items;
  grow(old, 40);
  r.items = [5, 6, 7];
  s += r.items.length + r.items[2] + old.length + old[39];

  // Frozen and sealed holders, and an accessor field.
  const frozen = Object.freeze({ items: [1] as number[] });
  grow(frozen.items, 50);
  s += frozen.items.length + frozen.items[49] + peek(frozen.items);
  const sealed = Object.seal({ items: [2] as number[] });
  grow(sealed.items, 50);
  s += sealed.items.length + sealed.items[49];
  let backing: number[] = [3];
  let gets = 0;
  const acc = {
    get items(): number[] {
      gets++;
      return backing;
    },
  };
  grow(acc.items, 50);
  s += acc.items.length + acc.items[49] + gets;
  return "fields:" + s + ":" + Object.isFrozen(frozen) + Object.isSealed(sealed);
}

// Locals and parameters, and the generic holder walk.
function locals(p: number[]): string {
  const a: number[] = [];
  grow(a, 90);
  grow(p, 90);
  let s = a.length + p.length + a[80] + p[80];
  churn();
  s += sum(a) + sum(p) + peek(a) + peek(p);
  const box = { arr: [1, 2, 3] as number[] };
  const w = use("walk", () => box.arr, (i, v) => {
    box.arr[i] = v;
  });
  grow(box.arr, 30);
  return "locals:" + s + ":" + w + ":" + use("walk2", () => box.arr, (i, v) => {
    box.arr[i] = v;
  });
}

// Identity through healed and stale holders.
function identity(): string {
  const a: number[] = [1];
  const holder = { arr: a };
  const m = new Map<number[], string>();
  m.set(a, "m");
  const set = new Set<number[]>([a]);
  const w = new WeakMap<object, string>();
  w.set(holder.arr, "w");
  grow(holder.arr, 60);
  const n = holder.arr.length + holder.arr[5];
  churn();
  return [
    a === holder.arr,
    m.get(holder.arr),
    m.get(a),
    set.has(holder.arr),
    w.get(a),
    w.get(holder.arr),
    n,
    a.length,
  ].join(",");
}

console.log(moduleHolders());
console.log(boxedAndCaptured());
console.log(fields());
console.log(locals([]));
console.log(identity());
