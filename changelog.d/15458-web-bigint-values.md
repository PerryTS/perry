- **BigInt on `--target web`.** A bigint literal and `BigInt(x)` were
  `undefined` on the web target, and `-`, `*`, `/`, the bitwise operators,
  unary `-` / `~` and `<` / `<=` / `>` / `>=` read every operand as an f64. A
  bigint is now a handle shared by equal values, so `typeof`, `String()`,
  `===`, truthiness and BigInt64Array elements behave as in Node. Those
  operators stay inline f64 code when both operands are plain numbers and
  otherwise apply the JS operator, so bigint arithmetic, mixing a bigint with
  a number (TypeError) and comparing strings follow Node. `**` no longer reads
  a program's replacement of `Math.pow`.
