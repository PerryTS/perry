// A process listener gets what the host passes for its event: a signal
// listener that never fires stays silent, an uncaughtException listener reads
// the thrown program error, an unhandledRejection listener gets the reason and
// the promise, the exit listener the code.
class AppError extends Error {
  code: number;
  constructor(msg: string) {
    super(msg);
    this.code = 7;
  }
}
process.on("SIGTERM", () => {
  console.log("sigterm");
});
process.on("uncaughtException", (e: any) => {
  console.log("uncaught", e instanceof AppError, e.code, e.message);
});
process.on("unhandledRejection", (reason: any, p: any) => {
  console.log("unhandled", reason instanceof AppError, reason.code, p instanceof Promise);
});
process.on("exit", (code: any) => {
  console.log("exit", typeof code, code);
});
setTimeout(() => {
  throw new AppError("from timer");
}, 0);
Promise.reject(new AppError("from promise"));
