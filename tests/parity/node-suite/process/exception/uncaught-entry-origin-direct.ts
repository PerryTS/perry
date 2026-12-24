// The origin of an error the ES module entry throws without any top-level await.
process.on("uncaughtExceptionMonitor", (e: any, origin: any) => console.log("monitor", e.message, origin));
process.on("uncaughtException", (e: any, origin: any) => console.log("listener", e.message, origin));
throw new Error("entry");
export {};
