// A store into the global object under a key known only at run time may replace any global function or namespace.
const key = (x: string): string => JSON.parse(JSON.stringify([x]))[0];
console.log("before", typeof fetch, typeof queueMicrotask, typeof Math.min);
(globalThis as any)[key("fetch")] = 5;
console.log("fetch", typeof fetch, typeof fetch === "function", typeof queueMicrotask);
(globalThis as any)[key("queueMicrotask")] = undefined;
console.log("queueMicrotask", typeof queueMicrotask);
(globalThis as any)[key("Math")] = { min: "m" };
console.log("Math", typeof Math.min, typeof Math.max);
