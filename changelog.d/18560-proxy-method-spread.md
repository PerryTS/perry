`p.method(...args)` on a binding that holds a `new Proxy(...)` passes the Proxy as `this`. It passed `undefined`, so `p.push(...a)` threw a TypeError.
