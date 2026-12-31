// Exported memories, globals and tables have their methods when nothing read
// a WebAssembly constructor before: keep any such read below the marked line.
// The module is:
// (module
//   (memory (export "memory") 1 3)
//   (global (export "global") (mut i32) (i32.const 7))
//   (table (export "table") 2 5 funcref)
//   (func $answer (export "answer") (result i32) (i32.const 42))
//   (elem (i32.const 0) $answer))
const bytes = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 5, 1, 96, 0, 1, 127, 3, 2, 1, 0, 4, 5, 1, 112, 1,
  2, 5, 5, 4, 1, 1, 1, 3, 6, 6, 1, 127, 1, 65, 7, 11, 7, 36, 4, 6, 109, 101, 109, 111,
  114, 121, 2, 0, 6, 103, 108, 111, 98, 97, 108, 3, 0, 5, 116, 97, 98, 108, 101, 1, 0, 6, 97, 110,
  115, 119, 101, 114, 0, 0, 9, 7, 1, 0, 65, 0, 11, 1, 0, 10, 6, 1, 4, 0, 65, 42, 11,
]);
const { module, instance } = await WebAssembly.instantiate(bytes, {});
const { memory, global, table, answer } = instance.exports as any;
const own = (value: any, name: string) => Object.hasOwn(Object.getPrototypeOf(value), name);
console.log(own(memory, 'grow'), own(memory, 'buffer'), own(global, 'value'), own(global, 'valueOf'));
console.log(own(table, 'get'), own(table, 'set'), own(table, 'grow'), own(table, 'length'));

console.log(typeof table.get, table.length, table.get(0)(), table.get(1));
table.set(1, answer);
console.log(table.get(1) === answer, table.grow(1), table.length, table.get(2));
global.value = 9;
console.log(global.value, global.valueOf());
console.log(memory.grow(1), memory.buffer.byteLength);

// Reads of the constructors start here.
console.log(memory instanceof WebAssembly.Memory, global instanceof WebAssembly.Global);
console.log(table instanceof WebAssembly.Table, module instanceof WebAssembly.Module);
console.log(Object.getPrototypeOf(table) === WebAssembly.Table.prototype);
