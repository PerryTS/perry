- **Interpreted code makes no store into ⊤ an intrinsic write and replaces no
  namespace member.** With an interpreter linked (`eval`, `new Function`,
  `vm`), a program store under a computed key into a value unknown code holds
  no longer counts as a write of `Array.prototype` or another intrinsic, and
  `console.warn(o)` no longer hands `o` to a `warn` interpreted code might
  have replaced.
