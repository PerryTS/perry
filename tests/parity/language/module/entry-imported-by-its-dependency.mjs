// A dependency imports the entry while it runs itself, and the program has a
// listener for uncaught errors: the entry waits for its dependencies, and a
// module of the cycle gets its namespace once the entry has run.
import "./fixtures/entry_import/first.mjs";
console.log("entry body");
export const value = "entry";
