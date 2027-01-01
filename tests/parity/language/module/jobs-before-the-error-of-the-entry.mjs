// The entry throws: the promise jobs its dependency and it have queued run
// before the error ends the program, a tick and a timer do not.
import "./fixtures/entry_import/queues_jobs.mjs";
Promise.resolve().then(() => console.log("entry job"));
process.nextTick(() => console.log("tick"));
setTimeout(() => console.log("timer"), 0);
console.log("entry body");
throw new Error("entry failed");
