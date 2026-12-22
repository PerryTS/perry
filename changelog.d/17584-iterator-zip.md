- **`Iterator.zip` and `Iterator.zipKeyed`.** The joint-iteration statics are
  real functions on the `Iterator` constructor: the `shortest`, `longest` (with
  `padding`) and `strict` modes, zipKeyed's null-prototype records, and
  `IteratorCloseAll` on early exit. They were missing, so a call threw
  `TypeError: value is not a function`.
