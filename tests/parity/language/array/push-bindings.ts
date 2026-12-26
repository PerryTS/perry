// `push` on an array held by a module variable, by a captured variable and by a
// captured variable that is reassigned. The append runs inline there, and only
// a grown array writes its new address back to the variable.
const log = (name: string, ...rest: unknown[]): void => console.log(name + ':', JSON.stringify(rest));

// --- the variable names the grown array ---
const moduleStack: number[] = [];
function fillModule(n: number): number {
  let last = 0;
  for (let i = 0; i < n; i++) last = moduleStack.push(i * 0.5);
  return last;
}
log('module', fillModule(40), moduleStack.length, moduleStack[39]);
function captured(n: number): unknown[] {
  const list: { v: number }[] = [];
  let other: number[] = [];
  const add = (v: number): number => list.push({ v });
  const addOther = (v: number): number => other.push(v);
  let r = 0;
  for (let i = 0; i < n; i++) r += add(i) + addOther(i);
  const before = other;
  other = [];
  addOther(7);
  return [r, list.length, list[n - 1], before.length, before[n - 1], other];
}
log('captured', ...captured(30));

// --- the argument changes the array: its length is read afterwards ---
let grown: number[] = [];
const grownAlias = grown;
function growIt(v: number): number {
  for (let i = 0; i < 50; i++) grown.push(i);
  return v;
}
log('growing argument', grown.push(growIt(-1)), grown.length, grownAlias.length, grownAlias[50]);
let emptied: number[] = [1, 2, 3];
function emptyIt(v: number): number { emptied.length = 0; return v; }
log('emptying argument', emptied.push(emptyIt(8)), emptied);
let froze: number[] = [1];
function freezeIt(v: number): number { Object.freeze(froze); return v; }
try { log('freezing argument', froze.push(freezeIt(2))); } catch (e) { log('freezing argument', (e as Error).constructor.name, froze); }

// --- receivers that must leave the inline append ---
let target: number[] = [];
const pushModule = (v: number): number => target.push(v);
function pushCaptured(a: number[]): (v: number) => number {
  let l = a;
  return (v: number): number => { if (v < 0) l = []; return l.push(v); };
}
const hits: unknown[] = [];
const receivers: [string, () => number[]][] = [
  ['plain', () => [1, 2]],
  ['frozen', () => Object.freeze([1, 2]) as unknown as number[]],
  ['sealed', () => Object.seal([1, 2])],
  ['not extensible', () => Object.preventExtensions([1, 2])],
  ['fixed length', () => Object.defineProperty([1, 2], 'length', { writable: false })],
  ['inherited setter', () => Object.setPrototypeOf([1, 2], Object.create(Array.prototype, { 2: { set(v) { hits.push(v); } } }))],
  ['inherited read-only', () => Object.setPrototypeOf([1, 2], Object.create(Array.prototype, { 2: { value: 0, writable: false } }))],
];
for (const [name, make] of receivers) {
  for (const [where, push] of [['module', (a: number[]) => { target = a; return pushModule(3); }], ['captured', (a: number[]) => pushCaptured(a)(3)]] as const) {
    const a = make();
    let r: unknown;
    try { r = push(a); } catch (e) { r = (e as Error).constructor.name; }
    log(name + ' ' + where, r, a.length, Object.hasOwn(a, 2), hits.length);
  }
}

// --- values that change the array's element kind, or lie about their type ---
const kinds: unknown[] = [];
for (const v of [1, 2.5, NaN, -0, 'a', 'a long enough heap string', null, undefined, true, 10n, { a: 1 }, [2], 3.5]) kinds.push(v);
log('kinds', kinds.length, Number.isNaN(kinds[2]), Object.is(kinds[3], -0), typeof kinds[9], 7 in kinds, kinds.slice(4, 9), kinds.slice(10));
const lying: number[] = [];
const source = ['x', { y: 1 }, 3, NaN, null] as unknown as number[];
for (let i = 0; i < source.length; i++) lying.push(source[i]);
log('annotated number', lying, typeof lying[0], lying.length);

// --- an emptied array is filled again without growing ---
const reused: number[] = [];
for (let round = 0; round < 3; round++) {
  reused.length = 0;
  for (let i = 0; i < 20; i++) reused.push(i + round);
}
log('filled again', reused.length, reused[0], reused[19], reused[20]);
export {};
