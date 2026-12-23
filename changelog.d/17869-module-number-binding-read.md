A module-level `let`, `const` or `var` that the whole-program analysis proves to
hold only Numbers is read without a type test: arithmetic on it takes no
dynamic path and `++`/`--` take no ToNumeric step. A binding that can receive
any other value, or be read before its first store, is unchanged.
`PERRY_FACTS_NUMBER_GLOBALS=0` turns this off.
