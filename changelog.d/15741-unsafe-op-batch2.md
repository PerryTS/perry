`perry-codegen`, `perry-component-host` and `perry-ext-zlib` pass `unsafe_op_in_unsafe_fn`: their unsafe fn bodies sit in explicit `unsafe` blocks and each crate root denies the lint.
