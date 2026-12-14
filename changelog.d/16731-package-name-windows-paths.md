- **Package attribution on Windows paths.** Capability, audit and eval
  attribution derived a module's npm package from its source path by splitting
  on `/`, so a `node_modules\@scope\pkg\...` path on Windows named no package.
  One HIR helper now normalizes separators and builds `@scope/pkg`, and the
  compiler's bootstrap and module discovery use it instead of their own copy.
