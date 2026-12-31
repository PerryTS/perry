// A value that only a wasm global or table holds stays alive and stays itself
// across collections, and JS and wasm see the same table elements. The module is:
// (module
//   (import "env" "make" (func $make (param i32) (result externref)))
//   (import "env" "see" (func $see (param externref)))
//   (import "env" "shared" (global $shared (mut externref)))
//   (global $g (export "g") (mut externref) (ref.null extern))
//   (table $t (export "t") 4 externref)
//   (func (export "keep")
//     (global.set $g (call $make (i32.const 0)))
//     (table.set $t (i32.const 1) (call $make (i32.const 1)))
//     (global.set $shared (call $make (i32.const 2))))
//   (func (export "show")
//     (call $see (global.get $g))
//     (call $see (table.get $t (i32.const 0)))
//     (call $see (table.get $t (i32.const 1)))
//     (call $see (global.get $shared)))
//   (func (export "put") (param i32 externref) (table.set $t (local.get 0) (local.get 1)))
//   (func (export "get") (param i32) (result externref) (table.get $t (local.get 0)))
//   (func (export "grow") (param externref i32) (result i32) (table.grow $t (local.get 0) (local.get 1)))
//   (func (export "pass") (param externref) (result externref) local.get 0))
const bytes = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 29, 6, 96, 1, 127, 1, 111, 96, 1, 111, 0, 96, 0, 0, 96,
  2, 127, 111, 0, 96, 2, 111, 127, 1, 127, 96, 1, 111, 1, 111, 2, 36, 3, 3, 101, 110, 118, 4, 109,
  97, 107, 101, 0, 0, 3, 101, 110, 118, 3, 115, 101, 101, 0, 1, 3, 101, 110, 118, 6, 115, 104, 97, 114,
  101, 100, 3, 111, 1, 3, 7, 6, 2, 2, 3, 0, 4, 5, 4, 4, 1, 111, 0, 4, 6, 6, 1, 111,
  1, 208, 111, 11, 7, 49, 8, 1, 103, 3, 1, 1, 116, 1, 0, 4, 107, 101, 101, 112, 0, 2, 4, 115,
  104, 111, 119, 0, 3, 3, 112, 117, 116, 0, 4, 3, 103, 101, 116, 0, 5, 4, 103, 114, 111, 119, 0, 6,
  4, 112, 97, 115, 115, 0, 7, 10, 78, 6, 22, 0, 65, 0, 16, 0, 36, 1, 65, 1, 65, 1, 16, 0,
  38, 0, 65, 2, 16, 0, 36, 0, 11, 22, 0, 35, 1, 16, 1, 65, 0, 37, 0, 16, 1, 65, 1, 37,
  0, 16, 1, 35, 0, 16, 1, 11, 8, 0, 32, 0, 32, 1, 38, 0, 11, 6, 0, 32, 0, 37, 0, 11,
  9, 0, 32, 0, 32, 1, 252, 15, 0, 11, 4, 0, 32, 0, 11,
]);
const shared = new WebAssembly.Global({ value: 'externref', mutable: true } as any);
const lines: string[] = [];
const env = {
  shared,
  make: (n: number) => ({ tag: `made${n}`, list: [n, n + 1] }),
  see: (value: any) => lines.push(value === null ? 'null' : `${value.tag}:${value.list.join('+')}`),
};
const instance = new WebAssembly.Instance(new WebAssembly.Module(bytes), { env });
const ex = instance.exports as any;

function churn(): number {
  let sum = 0;
  for (let i = 0; i < 300000; i++) sum += [i, { tag: `waste${i}` }].length;
  (globalThis as any).gc?.();
  return sum;
}

ex.keep();
ex.t.set(0, { tag: 'set', list: [7] });
churn();
ex.show();
churn();
ex.show();
console.log(lines.join(' '));
console.log(ex.g.value.tag, ex.t.get(0).tag, ex.t.get(1).tag, (shared.value as any).tag);

// Many values that pass through and are dropped do not disturb the held ones.
let same = 0;
for (let i = 0; i < 20000; i++) {
  const value = { i };
  if (ex.pass(value) === value) same++;
}
churn();
lines.length = 0;
ex.show();
console.log(same, lines.join(' '));

// wasm replaces what JS stored and the reverse.
const a = { tag: 'a' };
const b = { tag: 'b' };
ex.t.set(2, a);
console.log(ex.get(2) === a, ex.t.get(2) === a);
ex.put(2, b);
console.log(ex.t.get(2) === b, ex.get(2) === b);
ex.put(2, null);
console.log(ex.t.get(2), ex.get(2));
ex.t.set(2, undefined);
console.log(ex.t.get(2), ex.get(2));
console.log(ex.t.length, ex.grow(a, 2), ex.t.length, ex.t.get(5) === a);
console.log(ex.t.grow(1, b), ex.t.length, ex.get(6) === b);
ex.t.set(3, ex.pass);
console.log(ex.get(3) === ex.pass, ex.t.get(3) === ex.pass);

// A table made by JS.
const table = new WebAssembly.Table({ element: 'externref', initial: 2, maximum: 5 } as any);
console.log(table.length, table.get(0), table.grow(1, 'x' as any), table.get(2));
table.set(1, { tag: 'own' } as any);
churn();
console.log((table.get(1) as any).tag);
