// Preloaded into the generated host: stands in for a UI adapter that takes the event
// loop before _start returns. The host still runs the real guest callbacks.
const { instantiate, promising } = WebAssembly;
const release = process.argv[2] === "release";
let guest, started = false, yielded = true, released = false, turns = 0;
WebAssembly.instantiate = async (...args) => {
    const instance = await instantiate(...args);
    guest = instance.exports;
    guest.js_set_event_loop_host_driven(1);
    if (!guest.js_event_loop_host_driven()) throw new Error("handoff failed");
    return instance;
};
WebAssembly.promising = fn => {
    const call = promising(fn);
    if (fn === guest._start) return async () => {
        await call();
        started = true;
    };
    if (fn !== guest.perry_web_loop_turn) return call;
    return async () => {
        if (!started || !yielded || released) throw new Error("unexpected host turn");
        turns++;
        yielded = false;
        const delay = await call();
        // Queue before the host's next wake. A microtask alone must not count as a yield.
        if (delay >= 0) setTimeout(() => {
            yielded = true;
            if (release) {
                guest.js_set_event_loop_host_driven(0);
                released = true;
            }
        }, 0);
        return delay;
    };
};
process.on("beforeExit", () => {
    if (release ? !released || turns !== 1 : turns < 2) throw new Error("missing handoff");
});
