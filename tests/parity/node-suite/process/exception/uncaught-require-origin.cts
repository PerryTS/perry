// The error of a CommonJS entry is a plain exception.
require("node:fs");
process.on("uncaughtExceptionMonitor", (e: any, origin: any) => console.log("monitor", e.message, origin));
process.on("uncaughtException", (e: any, origin: any) => console.log("listener", e.message, origin));
throw new Error("entry");
