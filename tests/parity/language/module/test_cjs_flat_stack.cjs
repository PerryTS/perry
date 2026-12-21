// R-CJS-FLAT: a flat module's top-level frame keeps Node's CommonJS name and
// file; its functions keep their frames (err.stack). Behaviour is Node's.
// (A class method's own frame is missing from perry's stacks in both forms,
// before R-CJS-FLAT too: not asserted here.)
const d = require("./fixtures/cjs_flat/stack_dep.cjs");
console.log(d.top, d.fnFrame);
console.log(d.frame(d.caller(), "test_cjs_flat_stack.cjs"));
