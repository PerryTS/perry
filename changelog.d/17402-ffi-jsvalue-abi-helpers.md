`perry_ffi::JsValue` gains `to_abi()` and `from_abi()`, the `f64` form a
manifest `"jsvalue"` parameter or return crosses in. A native export declared
`-> JsValue` returned its value in the integer register while the caller reads
the float one; the `JsValue` docs and the manifest reference now say to declare
`-> f64` and convert with these helpers.
