process.nextTick(() => console.log("tick"));
Promise.resolve().then(() => console.log("promise")).then(() => console.log("second promise"));
queueMicrotask(() => console.log("microtask"));
throw new Error("dependency");
