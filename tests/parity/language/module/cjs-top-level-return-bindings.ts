// Node's module wrapper takes `module`, `exports` and `require` as
// parameters, so a `var` redeclaring one keeps the wrapper's value, and a
// taken top-level `return` leaves every later export unset.
import vars from "./fixtures/cjs_top_level_return_var_module.cjs";
import defaultClass from "./fixtures/cjs_top_level_return_default_class.cjs";
import * as named from "./fixtures/cjs_top_level_return_named_class.cjs";
console.log(JSON.stringify(vars));
console.log(typeof defaultClass, JSON.stringify(defaultClass));
console.log(typeof named.B, JSON.stringify(named.default));
