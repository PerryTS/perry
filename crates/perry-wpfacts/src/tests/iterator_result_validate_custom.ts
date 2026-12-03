class Custom { probeCustom() { return 2; } }
class Unused { probeCustom() { return 4; } }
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
    for await (const y of new Source()) { y.probeCustom(); }
}
run();
new Unused();
