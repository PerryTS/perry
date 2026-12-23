process.on("uncaughtException", (e: any) => console.log("listener", e.message));
process.on("exit", (code) => console.log("exit", code));
setTimeout(() => console.log("timer"), 1);
