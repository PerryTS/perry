// `export {}` alone makes the entry an ES module: its promise jobs run before
// its ticks (#18079).
export {};
process.nextTick(() => console.log("tick"));
Promise.resolve().then(() => console.log("promise"));
