// A dependency queues jobs and then throws: Node runs the promise jobs, then the
// listener, then the ticks, as for an error of the entry itself.
import "./fixtures/uncaught_listener.ts";
import "./fixtures/uncaught_queued_jobs.ts";

console.log("entry is never evaluated");
