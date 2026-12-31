// An import with several results returns an iterable of exactly as many, and
// each is converted in turn. The module is:
// (module
//   (import "env" "pair" (func $pair (result i32 externref i64 f64)))
//   (func (export "run") (result f64 i64 externref i32) (local i32 externref i64 f64)
//     call $pair
//     local.set 3 local.set 2 local.set 1 local.set 0
//     local.get 3 local.get 2 local.get 1 local.get 0))
const bytes = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 15, 2, 96, 0, 4, 127, 111, 126, 124, 96, 0, 4, 124, 126, 111,
  127, 2, 12, 1, 3, 101, 110, 118, 4, 112, 97, 105, 114, 0, 0, 3, 2, 1, 1, 7, 7, 1, 3, 114,
  117, 110, 0, 1, 10, 30, 1, 28, 4, 1, 127, 1, 111, 1, 126, 1, 124, 16, 0, 33, 3, 33, 2, 33,
  1, 33, 0, 32, 3, 32, 2, 32, 1, 32, 0, 11,
]);
const module = new WebAssembly.Module(bytes);
const held = { tag: 'held' };

function waste(): void {
  for (let i = 0; i < 50000; i++) [i, { tag: `waste${i}` }].length;
  (globalThis as any).gc?.();
}

function* generated() {
  yield 1;
  yield held;
  waste();
  yield 2n;
  yield 3;
}

const cases: [string, () => any][] = [
  ['array', () => [4, held, 5n, 2.5]],
  ['set', () => new Set<any>([1, held, 2n, 3])],
  ['generator', generated],
  ['valueOf that collects', () => [
    { valueOf() { waste(); return 7; } },
    { tag: `new${1}` },
    8n,
    { valueOf() { waste(); return '9.5'; } },
  ]],
  ['too few', () => [1, held]],
  ['too many', () => [1, held, 2n, 3, 4]],
  ['number', () => 7],
  ['undefined', () => undefined],
  ['array-like', () => ({ length: 4 })],
  ['valueOf that throws', () => [{ valueOf() { throw new RangeError('no'); } }, held, 1n, 1]],
];
for (const [name, pair] of cases) {
  const { run } = new WebAssembly.Instance(module, { env: { pair } }).exports as any;
  try {
    const [f64, i64, ref, i32] = run();
    console.log(name, f64, i64, ref.tag, ref === held, i32);
  } catch (error: any) {
    console.log(name, error.name, error instanceof RangeError ? error.message : '');
  }
}
