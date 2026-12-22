// A CommonJS body is a function, so a braced top-level `return` is legal and
// ends only the body: the module still exports what it set before it.
import kept from "./fixtures/cjs_top_level_return_kept.cjs";
import taken from "./fixtures/cjs_top_level_return_taken.cjs";
console.log(kept);
console.log(JSON.stringify(taken));
