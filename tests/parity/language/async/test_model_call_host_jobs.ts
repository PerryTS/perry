async function jobs() {
    await new Promise<void>(done => {
        const handle = setInterval(function(a, b, c) {
            clearInterval(handle);
            console.log(arguments.length, a, b.tag, c === undefined);
            done();
        }, 1, 2, {tag: 3});
    });
    await new Promise<void>(done => process.nextTick(function(x, y) {
        console.log(arguments.length, x, y === undefined);
        done();
    }, 4));
    await new Promise<void>(done => queueMicrotask(function(x) {
        console.log(arguments.length, x === undefined);
        done();
    }, 5));
}
jobs();
