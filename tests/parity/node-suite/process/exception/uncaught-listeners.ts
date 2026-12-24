// What an uncaught error passes on its way: the monitor, then the listener,
// each with the origin, for a thrown error and for an unhandled rejection.
process.on("uncaughtExceptionMonitor", (error: any, origin: any) => {
  console.log("monitor", error.message, origin);
});
process.on("uncaughtException", (error: any, origin: any) => {
  console.log("listener", error.message, origin);
});
setTimeout(() => {
  throw new Error("thrown");
}, 1);
setTimeout(() => {
  Promise.reject(new Error("rejected"));
}, 10);
setTimeout(() => console.log("end"), 30);
