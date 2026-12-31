// An exported function takes and returns `externref`s: any JavaScript value, the
// same one back, and null as the null reference (#17167). The module is:
// (module
//   (import "env" "pair" (func $pair (param i64 externref) (result externref)))
//   (func (export "f") (param externref))
//   (func (export "id") (param externref) (result externref) local.get 0)
//   (func (export "none") (result externref) ref.null extern)
//   (func (export "isNull") (param externref) (result i32) local.get 0 ref.is_null)
//   (func (export "swap") (param externref i32 externref) (result externref i64 externref i32)
//     local.get 2 i64.const 9 local.get 0 local.get 1)
//   (func (export "viaImport") (param externref) (result externref) i64.const 5 local.get 0 call $pair)
//   (global (export "g") (mut externref) (ref.null extern))
//   (func (export "add") (param i32) (result i32) local.get 0 i32.const 1 i32.add))
const bytes = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 40, 7, 96, 2, 126, 111, 1, 111, 96, 1, 111, 0, 96, 1, 111,
  1, 111, 96, 0, 1, 111, 96, 1, 111, 1, 127, 96, 3, 111, 127, 111, 4, 111, 126, 111, 127, 96, 1, 127,
  1, 127, 2, 12, 1, 3, 101, 110, 118, 4, 112, 97, 105, 114, 0, 0, 3, 8, 7, 1, 2, 3, 4, 5,
  2, 6, 6, 6, 1, 111, 1, 208, 111, 11, 7, 55, 8, 1, 102, 0, 1, 2, 105, 100, 0, 2, 4, 110,
  111, 110, 101, 0, 3, 6, 105, 115, 78, 117, 108, 108, 0, 4, 4, 115, 119, 97, 112, 0, 5, 9, 118, 105,
  97, 73, 109, 112, 111, 114, 116, 0, 6, 1, 103, 3, 0, 3, 97, 100, 100, 0, 7, 10, 48, 7, 2, 0,
  11, 4, 0, 32, 0, 11, 4, 0, 208, 111, 11, 5, 0, 32, 0, 209, 11, 10, 0, 32, 2, 66, 9, 32,
  0, 32, 1, 11, 8, 0, 66, 5, 32, 0, 16, 0, 11, 7, 0, 32, 0, 65, 1, 106, 11,
]);
const seen: unknown[] = [];
const env = {
  pair: (n: bigint, value: unknown) => {
    seen.push(n, value);
    return value;
  },
};
const instance = new WebAssembly.Instance(new WebAssembly.Module(bytes), { env });
const ex = instance.exports as any;
console.log('i32', ex.add(41), 'void', ex.f(null), ex.f({}));

const object = { name: 'logger' };
const values: unknown[] = [
  null, undefined, object, () => 1, [1, 2], 'text', '', 42, 1.5, -0, NaN, true, false, 10n, 2n ** 70n, Symbol.for('s'), ex.add,
];
for (const value of values) {
  const same = Object.is(ex.id(value), value) && Object.is(ex.viaImport(value), value);
  console.log(typeof value, same, seen.at(-2), Object.is(seen.at(-1), value), ex.isNull(value));
}
console.log('none', ex.none(), 'missing', ex.id(), ex.isNull());

// Several results, with a BigInt between two references.
const results = ex.swap(object, 7, values);
console.log(Array.isArray(results), results.length, results[0] === values, results[1], results[2] === object, results[3]);

// A later argument whose conversion runs code and allocates.
const busy = {
  valueOf() {
    let sum = 0;
    for (let i = 0; i < 50000; i++) sum += [i, { i }].length;
    return sum;
  },
};
const mixed = ex.swap({ first: 1 }, busy, { last: 3 });
console.log(mixed[2].first, mixed[3], mixed[0].last);

// Globals.
console.log('global', ex.g.value);
ex.g.value = object;
console.log(ex.g.value === object);
ex.g.value = undefined;
console.log(ex.g.value);
ex.g.value = null;
console.log(ex.g.value);
const made = new WebAssembly.Global({ value: 'externref', mutable: true } as any, object as any);
console.log((made.value as any) === object, new WebAssembly.Global({ value: 'externref' } as any).value);
