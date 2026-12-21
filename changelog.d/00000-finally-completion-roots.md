An object thrown through a `finally` block that allocates arrives whole. A
garbage collection inside the block could leave the thrown value pointing at
its old copy, which was then caught as `{}`. The same holds for the iterator,
entry and error a `Map`, `Set`, `WeakMap` or `WeakSet` constructor keeps while
it runs user code, and for `Intl.ListFormat`, disposable stacks and
`SuppressedError`.
