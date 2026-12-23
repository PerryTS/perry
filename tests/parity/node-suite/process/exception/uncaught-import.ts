// A dependency throws while it is imported: the listener an earlier import
// registered takes the error, the rest of the graph is not evaluated, and the
// event loop runs.
import "./fixtures/uncaught_listener.ts";
import "./fixtures/uncaught_dependency.ts";
import "./fixtures/uncaught_sibling.ts";

console.log("entry is never evaluated");
