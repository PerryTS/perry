Fixed: `"x" + n` and `n + "x"` use the `valueOf` of an object, and throw a `TypeError` for a Symbol, when `n` is declared a number.
