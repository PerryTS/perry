// An error after a top-level await is reported before the ticks and timers the
// module queued.
process.on("uncaughtException", (e: any) => console.log("listener", e.message));
process.on("exit", (code) => console.log("exit", code));
await new Promise((resolve) => setTimeout(resolve, 1));
console.log("resumed");
setTimeout(() => console.log("timer"), 5);
process.nextTick(() => console.log("tick"));
Promise.resolve().then(() => console.log("microtask"));
throw new Error("x");
