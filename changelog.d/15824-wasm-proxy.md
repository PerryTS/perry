`--target web`: `new Proxy` and `Proxy.revocable` make proxies whose operations run the handler's traps, so `Array.isArray` of a proxied array is `true` and a revoked proxy throws.
