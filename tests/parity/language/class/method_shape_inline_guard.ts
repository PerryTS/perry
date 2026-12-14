// Regression coverage for the inlined monomorphic method-shape guard.
import { Counter } from "./fixtures/method_shape_inline_guard/counter.ts"
import { invoke } from "./fixtures/method_shape_inline_guard/invoke.ts"

const own: any = new Counter()
console.log("base:", invoke(own))

const unrelated: any = {}
Object.defineProperty(unrelated, "locked", { value: 1, writable: false })
console.log("unrelated descriptor:", invoke(own))

own.value = () => 7
console.log("own:", invoke(own))
