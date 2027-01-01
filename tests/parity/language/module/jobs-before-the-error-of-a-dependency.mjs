// A dependency throws: the promise jobs of the one before it still run, and
// the entry does not.
import "./fixtures/entry_import/queues_jobs.mjs";
import "./fixtures/entry_import/throws.mjs";
console.log("entry body");
