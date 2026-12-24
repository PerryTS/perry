// The error of a CommonJS entry stays a plain exception, reported before the
// jobs it queued, when the program loads an ES module with a top-level await.
process.on("uncaughtExceptionMonitor", (e: any, origin: any) => console.log("monitor", e.message, origin));
process.on("uncaughtException", (e: any, origin: any) => console.log("listener", e.message, origin));
process.nextTick(() => console.log("tick"));
Promise.resolve().then(() => console.log("microtask"));
import("./fixtures/top-level-await.mjs").then(() => console.log("imported"));
throw new Error("entry");
