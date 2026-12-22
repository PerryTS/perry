A CommonJS module with a `return` inside a top-level block
(`if (x) { return; }`) compiles: the wrap finds top-level returns on the
syntax tree, so such a module keeps its factory instead of being emitted at
module scope, where the `return` failed LLVM codegen. The return ends only
the module body, as in Node: the module still exports what it set before it.
A body `var module;` (or `exports`, `require`) keeps the wrapper's value, and
a hoisted class assigned to `module.exports` or `exports.X` after such a
`return` is not surfaced as an export the module never set.
