declare function host_drop(fn: () => unknown): void;
declare function gc(): void;

// Each closure holds an object; the page drops every function at once. Once the
// page has collected them and the program released them, the objects go too.
const refs: WeakRef<object>[] = [];
for (let i = 0; i < 10000; i++) {
    const held = { i };
    if (i % 1000 === 0) refs.push(new WeakRef(held));
    host_drop(() => held.i);
    // A copy that fails hands out nothing.
    const failing: any = { f: () => held.i };
    failing.self = failing;
    try {
        host_drop(failing);
    } catch {}
}
console.log("handed out");
let polls = 0;
const poll = setInterval(() => {
    gc();
    const alive = refs.filter(ref => ref.deref() !== undefined).length;
    if (alive === 0 || ++polls === 200) {
        clearInterval(poll);
        console.log(alive === 0 ? "released" : "still alive " + alive);
    }
}, 25);
