// The uncaughtException listener throws: node does not hand the listener its own error again; the
// process ends with exit code 7 and the listener error.
let seen = 0;
process.on("uncaughtException", (e: any) => {
  seen++;
  console.log("listener " + seen + ": " + e.message);
  throw new Error("again");
});
process.nextTick(() => { throw new Error("boom"); });
setTimeout(() => console.log("not reached"), 50);
