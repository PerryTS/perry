`mock.property` of `node:test` works in a program that does not use `Proxy`
itself; it returned `undefined`. `import { hash, plugin } from "bun"` gives both
functions their members, such as `hash.xxHash64` and `plugin.clearAll`.
