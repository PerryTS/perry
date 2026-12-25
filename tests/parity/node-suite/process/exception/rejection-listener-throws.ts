// The error of an 'unhandledRejection' listener that throws is reported in place
// of the rejection (#18079).
process.on("uncaughtException", (e: any) => console.log("uncaught", e.message));
process.on("unhandledRejection", (e: any) => {
  console.log("rejection", e.message);
  if (e.message !== "kept") throw new Error("from listener of " + e.message);
});
process.on("exit", (code) => console.log("exit", code));
Promise.reject(new Error("first"));
setTimeout(() => {
  Promise.reject(new Error("later"));
  setTimeout(() => Promise.reject(new Error("kept")), 1);
}, 1);
