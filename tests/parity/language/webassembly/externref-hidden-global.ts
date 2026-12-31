// A module that keeps a reference where JS cannot reach it. The module is:
// (module
//   (global $g (mut externref) (ref.null extern))
//   (func (export "keep") (param externref) (global.set $g (local.get 0)))
//   (func (export "kept") (result externref) (global.get $g))
//   (func (export "pass") (param externref) (result externref) local.get 0))
const bytes = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 14, 3, 96, 1, 111, 0, 96, 0, 1, 111, 96, 1, 111, 1, 111,
  3, 4, 3, 0, 1, 2, 6, 6, 1, 111, 1, 208, 111, 11, 7, 22, 3, 4, 107, 101, 101, 112, 0, 0,
  4, 107, 101, 112, 116, 0, 1, 4, 112, 97, 115, 115, 0, 2, 10, 18, 3, 6, 0, 32, 0, 36, 0, 11,
  4, 0, 35, 0, 11, 4, 0, 32, 0, 11,
]);
const instance = new WebAssembly.Instance(new WebAssembly.Module(bytes));
const ex = instance.exports as any;
ex.keep({ tag: 'hidden', list: [1, 2] });
let same = 0;
for (let i = 0; i < 100000; i++) {
  const value = { i, text: `v${i}` };
  if (ex.pass(value) === value) same++;
}
(globalThis as any).gc?.();
console.log(same, JSON.stringify(ex.kept()));
ex.keep(null);
console.log(ex.kept());
