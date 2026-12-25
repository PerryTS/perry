// Nothing here is asynchronous, and the text "uncaughtException" is no listener:
// the error ends the process with a report and code 1.
export {};
console.log("before");
throw new Error("no uncaughtException listener");
