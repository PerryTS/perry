- **perry-wpfacts lib tests run again in debug builds.** The R-NEW-CLASS
  callee of each `new f(..)` site is read through `BindingNodes::of`, but the
  node was not in `Model::binding_reads`, so summary compression could drop
  its instance slots and the debug assertion in `of` aborted about 300 lib
  tests. The callee now keeps its slots like every other binding read. The
  `realmval` test no longer imports a `node:constants` member that the host
  platform does not export (`O_DIRECT` off Linux, #3902).
