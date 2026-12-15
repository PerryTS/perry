- **`Math.clz32` and `Math.imul` are inline for any Number operand.** `Math.clz32(x)`
  is the exact inline ToInt32 plus a count-leading-zeros instruction, and `Math.imul(a, b)`
  is two exact inline ToInt32 conversions and a 32-bit multiply, also when the operands are
  not proven int32 (NaN, ±Infinity, fractions and values past 2^32 convert as ECMA-262
  ToUint32/ToInt32 say). A non-Number operand is still coerced once, in argument order.
  oxipng-ts Anime.png: 47.70 G -> 47.02 G instructions (-1.4%).
