Promise.resolve().then(() => console.log("job 1")).then(() => console.log("job 2")).then(() => console.log("job 3"));
queueMicrotask(() => console.log("microtask"));
process.on("exit", (code) => console.log("exit", code));
console.log("dependency body");
