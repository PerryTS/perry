// Members that builtin exports carry themselves, on named imports.
import { inspect, promisify, types } from "node:util";
import { performance, PerformanceObserver } from "node:perf_hooks";
import { webcrypto } from "node:crypto";
import { EventEmitter } from "node:events";
import { posix, win32 } from "node:path";
import { strict } from "node:assert";
console.log(String(promisify.custom), String(inspect.custom));
console.log(typeof inspect.defaultOptions.depth, inspect.styles.number, types.isDate(new Date()));
console.log(typeof performance.now(), typeof performance.timeOrigin, performance.mark("m").name);
console.log(Array.isArray(PerformanceObserver.supportedEntryTypes));
console.log(webcrypto.getRandomValues(new Uint8Array(3)).length, webcrypto.randomUUID().length, typeof webcrypto.subtle.digest);
console.log(EventEmitter.defaultMaxListeners, posix.join("a", "b"), win32.join("a", "b"), strict.equal(1, 1));
