// R-U8-ARITH: the lane evaluates both arms of `c ? x : y` and both sides of
// `&&` / `||`. Where the side that JavaScript skips would run code or throw
// (an `undefined` object, a getter, a call, a binding in its temporal dead
// zone), the statement keeps its ordinary lowering.
interface Holder {
  f: Uint8Array;
}
let gets = 0;
class Getter {
  data: Uint8Array;
  constructor(data: Uint8Array) {
    this.data = data;
  }
  get f(): Uint8Array {
    gets++;
    return this.data;
  }
}
let calls = 0;
function fetch(a: Uint8Array): Uint8Array {
  calls++;
  return a;
}
function attempt(tag: string, run: () => unknown): void {
  let r: unknown;
  try {
    r = run();
  } catch (e) {
    r = (e as Error).name;
  }
  console.log(tag, r);
}

const low = new Uint8Array([1, 2, 3, 4]);
const high = new Uint8Array([101, 102, 103, 104]);
const holder: Holder = { f: new Uint8Array([11, 12, 13, 14]) };

// 1. `o` is undefined exactly when its arm is not taken.
function selectObject(a: Uint8Array, o: Holder | undefined): string {
  const out = new Uint8Array(4);
  for (let i = 0; i < 4; i++) out[i] = a[i] < 50 ? o!.f[i] : 7;
  return out.join();
}
function selectObjectElse(a: Uint8Array, o: Holder | undefined): string {
  const out = new Uint8Array(4);
  for (let i = 0; i < 4; i++) out[i] = a[i] >= 50 ? 7 : o!.f[i] + 1;
  return out.join();
}
function andObject(a: Uint8Array, o: Holder | undefined): string {
  const out = new Uint8Array(4);
  for (let i = 0; i < 4; i++) out[i] = a[i] < 50 && o!.f[i] < 13 ? a[i] : 7;
  return out.join();
}
function orObject(a: Uint8Array, o: Holder | undefined): string {
  const out = new Uint8Array(4);
  for (let i = 0; i < 4; i++) out[i] = a[i] >= 50 || o!.f[i] < 13 ? a[i] : 7;
  return out.join();
}
for (const run of [selectObject, selectObjectElse, andObject, orObject]) {
  attempt(run.name + " taken", () => run(low, holder));
  attempt(run.name + " untaken", () => run(high, undefined));
  attempt(run.name + " throws", () => run(low, undefined));
}

// 2. A getter runs only where its arm is taken.
function selectGetter(a: Uint8Array, g: Getter): string {
  const out = new Uint8Array(4);
  for (let i = 0; i < 4; i++) out[i] = a[i] < 50 ? g.f[i] : 7;
  return out.join();
}
function andGetter(a: Uint8Array, g: Getter): string {
  const out = new Uint8Array(4);
  for (let i = 0; i < 4; i++) out[i] = a[i] < 50 && g.f[i] < 13 ? a[i] : 7;
  return out.join();
}
function orGetter(a: Uint8Array, g: Getter): string {
  const out = new Uint8Array(4);
  for (let i = 0; i < 4; i++) out[i] = a[i] >= 50 || g.f[i] < 13 ? a[i] : 7;
  return out.join();
}
function selectCall(a: Uint8Array, b: Uint8Array): string {
  const out = new Uint8Array(4);
  for (let i = 0; i < 4; i++) out[i] = a[i] < 50 ? fetch(b)[i] : 7;
  return out.join();
}
{
  const g = new Getter(new Uint8Array([11, 12, 13, 14]));
  for (const run of [selectGetter, andGetter, orGetter]) {
    for (const a of [low, high]) {
      gets = 0;
      const r = run(a, g);
      console.log(run.name, r, "getter runs", gets);
    }
  }
  for (const a of [low, high]) {
    calls = 0;
    const r = selectCall(a, holder.f);
    console.log("selectCall", r, "calls", calls);
  }
}

// 3. A `let` in its dead zone, as the receiver or in the key.
function selectLate(a: Uint8Array): string {
  const out = new Uint8Array(4);
  const peek = (): number => late.length;
  for (let i = 0; i < 4; i++) out[i] = a[i] < 50 ? late[i] : 7;
  let late = holder.f;
  return out.join() + " " + peek();
}
function selectLateKey(a: Uint8Array): string {
  const out = new Uint8Array(4);
  const peek = (): number => at;
  for (let i = 0; i < 4; i++) out[i] = a[i] < 50 ? a[i + at] : 7;
  let at = 1;
  return out.join() + " " + peek();
}
function andLate(a: Uint8Array): string {
  const out = new Uint8Array(4);
  const peek = (): number => late.length;
  for (let i = 0; i < 4; i++) out[i] = a[i] < 50 && late[i] < 13 ? a[i] : 7;
  let late = holder.f;
  return out.join() + " " + peek();
}
function orLate(a: Uint8Array): string {
  const out = new Uint8Array(4);
  const peek = (): number => late.length;
  for (let i = 0; i < 4; i++) out[i] = a[i] >= 50 || late[i] < 13 ? a[i] : 7;
  let late = holder.f;
  return out.join() + " " + peek();
}
for (const run of [selectLate, selectLateKey, andLate, orLate]) {
  attempt(run.name + " untaken", () => run(high));
  attempt(run.name + " taken", () => run(low));
}
// The same for a module binding.
function moduleLate(a: Uint8Array): string {
  const out = new Uint8Array(4);
  for (let i = 0; i < 4; i++) out[i] = a[i] < 50 ? moduleTable[i] : 7;
  return out.join();
}
attempt("moduleLate untaken", () => moduleLate(high));
attempt("moduleLate taken", () => moduleLate(low));
const moduleTable = new Uint8Array([21, 22, 23, 24]);
attempt("moduleLate after", () => moduleLate(low));

// 4. A `const` of one switch clause is in its dead zone in the others.
function clauses(a: Uint8Array, which: number): string {
  const out = new Uint8Array(4);
  switch (which) {
    case 0:
      const d = a[1] - a[0];
      out[0] = d + 5;
      break;
    case 1:
      out[1] = d + 5;
      break;
    default:
      out[2] = 9;
  }
  return out.join();
}
for (const which of [0, 1, 2]) attempt("clause " + which, () => clauses(low, which));

// 5. A loop the compiler lowers more than once: each copy's `const` names the
// value of its own iteration.
function copies(nums: number[], a: Uint8Array): string {
  const out = new Uint8Array(16);
  let total = 0;
  for (let i = 0; i < nums.length; i++) {
    const d = a[i] - a[i - 1];
    out[i] = d + 5;
    total += nums[i];
  }
  return out.join() + " " + total;
}
{
  const a = new Uint8Array(12);
  for (let i = 0; i < 12; i++) a[i] = (i * i * 7 + 3) & 255;
  const nums: number[] = [];
  for (let i = 0; i < 16; i++) nums.push(i * 0.5);
  console.log("copies", copies(nums, a));
  const mixed: any[] = nums.slice();
  mixed[9] = "x";
  console.log("copies mixed", copies(mixed as number[], a));
}
