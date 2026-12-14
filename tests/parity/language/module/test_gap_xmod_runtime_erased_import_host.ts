// An inlined cross-module body declares its callees in the receiving module
// like a direct import would. c.ts inlines b.ts `bpp`, whose body calls a.ts
// `chans`; c.ts already has `import { type ColorType } from "./a.ts"`, a
// declaration of type specifiers only (runtime-erased). The inliner added the
// `chans` binding to that declaration, which binds nothing at runtime, so the
// link failed: undefined reference to `__perry_xmod_0_chans`.
import { work } from "./fixtures/xmod_runtime_erased_host/c.ts";
console.log(work(10));
