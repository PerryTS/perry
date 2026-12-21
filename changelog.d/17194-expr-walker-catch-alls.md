Nine hand-written HIR walkers stopped at every `Expr` variant they did not
name, so an assignment, capture or read under one (`Math.sin(x = 1)`,
`Reflect.apply(() => { x = 5 }, …)`) went unseen: closures sharing a binding
written there kept capturing it by value, a closure write there left its
target an int32 local, `has_any_mutation` and `expr_contains_local_get`
answered "no", and the `perry/thread` worker check missed the write. Each now
descends the variants it does not handle through `perry_hir::walker`, whose
match is exhaustive.

Eight more walkers had the same catch-all. Monomorphization now specializes,
retargets, pads (#5521) and type-substitutes generic and forward calls under
any variant (`Math.sin(id<number>(1))`), and the native-instance rewriters
turn `typeof s.write("x")` on a local, class-field or imported native instance
into the native call instead of a dynamic method call.
