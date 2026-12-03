class Custom { probe() { return 2; } }
class Unused { probe() { return 4; } }
class Cursor {
    done = false;
    next() {
        if (this.done) return { done: true, value: undefined };
        this.done = true;
        return { done: false, value: new Custom() };
    }
}
class Source {
    [Symbol.asyncIterator]() { return new Cursor(); }
}
async function run() {
    for await (const y of new Source()) { y.probe(); }
}
run();
new Unused();
