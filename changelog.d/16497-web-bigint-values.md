- **BigInt on `--target web`.** A bigint literal and `BigInt(x)` were
  `undefined` on the web target, and `-`, `*`, `/`, the bitwise operators,
  unary `-` / `~` and `<` / `<=` / `>` / `>=` read every operand as an f64. A
  bigint is now a handle shared by equal values, so `typeof`, `String()`,
  `===`, truthiness and BigInt64Array elements behave as in Node. Those
  operators stay inline f64 code when both operands are plain numbers and
  otherwise apply the JS operator, so bigint arithmetic, mixing a bigint with
  a number (TypeError) and comparing strings follow Node. `**` no longer reads
  a program's replacement of `Math.pow`.
- **BigInt `++` / `--`, async bodies and `BigInt.asIntN` on `--target web`.**
  `++` and `--` on a bigint local, module-level `let`, captured variable,
  property or element added the number 1, so `for (let i = 0n; i < n; i++)`
  went wrong; they now step a bigint by `1n` and convert a string, `null` or
  boolean first, as Node does, while plain numbers keep the inline f64 path.
  Compound assignments (`+=`, `<<=`, `**=`, ...) already reach the same
  operators. In an `async` function after an `await`, a bigint literal and
  `BigInt(x)` were `undefined` and `++` threw; they now match Node.
  `BigInt.asIntN` / `BigInt.asUintN` returned `undefined` and now call the
  host. The bits-based `is_truthy` import treats `0n` as falsy, and a
  `perry/thread` worker throws a TypeError when handed a bigint instead of
  converting it to a number, because a worker cannot operate on one.
