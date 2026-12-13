console.log("start");
Promise.resolve(1).then(x => console.log("microtask", x));
setTimeout(() => {
    console.log("timer");
    Promise.resolve(2).then(x => console.log("after timer", x));
    setImmediate(() => {
        console.log("check");
        setImmediate(() => console.log("next check"));
    });
}, 20);
