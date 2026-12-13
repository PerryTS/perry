console.log("start");
Promise.resolve(1).then(x => console.log("microtask", x));
setTimeout(() => console.log("timer"), 10);
