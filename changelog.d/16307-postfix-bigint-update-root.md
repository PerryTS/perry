Postfix `++`/`--` on a BigInt local (plain, captured, boxed or scope-env) holds the old value in a root across `js_numeric_step`, which allocates, instead of returning an unrooted register (#15566).
