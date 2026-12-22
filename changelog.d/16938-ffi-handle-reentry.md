- **Native handle closures can use the registry.** A native library that
  registered, took or dropped a handle inside a `with_handle` /
  `with_handle_mut` closure could deadlock: the closure ran under the handle
  map's shard lock, so a new handle that hashed to the same shard waited on
  itself (quickly on a 4-CPU Linux VM). Each payload now has its own cell;
  lookups release the map lock before the closure runs. Inside a closure, a
  nested `with_handle` of the same handle runs, a nested mutable borrow of it
  returns `None`, `take_handle` of it returns `None` and keeps it registered,
  and `drop_handle` of it removes the handle at once and drops the value when
  the closure returns; until then the root scans still trace that payload.
  perry-stdlib's handle registry gets the same cells.
  A garbage collection that starts inside a closure and would scan that
  closure's own payload mutably (or scan it at all under `with_handle_mut`)
  now stops the process with `PERRY_FFI_SCAN_IN_BORROW` instead of aliasing
  the closure's reference.
