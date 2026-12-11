// Receivers made by code the compiler does not see, or in another realm,
// behind an `import type` annotation.
import { runInNewContext } from "node:vm";
import type { Stack } from "./fixtures/type_only_stack.ts";
import { Stack as RealStack } from "./fixtures/type_only_stack.ts";

function pop(s: Stack): unknown {
  return s.pop();
}
console.log((pop(new RealStack(new RealStack(null, 1), 2)) as Stack).id);
const evaluate = (0, eval) as (s: string) => unknown;
console.log(pop(evaluate("({ pop() { return 'evaluated'; } })") as Stack));
console.log(pop(evaluate("[1, 2, 3]") as Stack));
console.log(pop(evaluate("new (class { pop() { return 'class in eval'; } })()") as Stack));
console.log(pop(runInNewContext("[4, 5, 6]") as Stack));
console.log(pop(runInNewContext("({ pop: () => 'other realm' })") as Stack));
const patch = new Function("s", "s.pop = () => 'patched by a Function body'; return s;");
console.log(pop(patch(new RealStack(null, 3)) as Stack));
