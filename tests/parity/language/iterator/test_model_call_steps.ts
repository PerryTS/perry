function stream() {
    let count = 0;
    return {
        [Symbol.iterator]() { console.log("factory", arguments.length); return this; },
        next(v?: any) {
            console.log("next", arguments.length, v);
            return {done: count++ > 0, value: 1};
        },
        return(v?: any) { console.log("close", arguments.length, v); return {done: true}; },
        throw(e?: any) { console.log("throw", arguments.length, e); return {done: true}; }
    };
}
async function run() {
    for (const x of stream()) break;
    for await (const x of stream()) break;
    const asyncIt = {
        [Symbol.asyncIterator]() { console.log("async factory", arguments.length); return stream(); }
    };
    for await (const x of asyncIt) break;
    try { for (const x of stream()) throw 1; } catch { console.log("caught"); }
    const [item] = stream();
    console.log(item, [...stream()].length);
    Array.from(stream(), function(v, i) { console.log("mapper", arguments.length, v, i); });
    try { Array.from(stream(), () => { throw 2; }); } catch { console.log("closed"); }
    const explicit = stream();
    explicit.next();
    explicit.next(undefined);
    explicit.next(3);
    explicit.throw(4);
    explicit.return(5);
    function* delegate(s: any) { yield* s; }
    const a = delegate(stream()); a.next(); a.next(6);
    const b = delegate(stream()); b.next(); b.throw(7);
    const c = delegate(stream()); c.next(); c.return(8);
    const noThrow: any = stream();
    delete noThrow.throw;
    const d = delegate(noThrow); d.next();
    try { d.throw(9); } catch { console.log("missing throw"); }
    setImmediate(Array.from, stream());
}
run();
