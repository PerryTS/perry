// import() evaluates in a job: what the module still has to do, and a job
// queued before the call, come before the namespace, also when a module imports
// itself. A module that runs for the first time does not run inside the call.
Promise.resolve().then(() => console.log("job before"));
import("./import-of-itself-order.mjs").then((ns) => console.log("itself", ns.value));
import("./fixtures/entry_import/first_run.mjs").then((ns) => console.log("other", ns.other));
console.log("end of body");
export const value = "done";
