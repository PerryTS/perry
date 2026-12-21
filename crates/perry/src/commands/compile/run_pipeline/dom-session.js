// Imported callbacks carry registry IDs. Queue them until the guest has
// unwound, including when a timer or another callback suspends in JSPI.
const events = [], terminators = [];
let timer, busy = false, disposed = false, ready = false, hidden = false, woken = false;
let finish, fail;
let invoke, invokeControl, invokeText, turn;
const encoder = new TextEncoder();
// A macrotask without the timer clamp: queued input resumes after the page had a turn.
const resume = new MessageChannel();
resume.port1.onmessage = () => pump();
const env = createWebDomImports({
    getMemory: () => getGuest().memory,
    resolveCallback(id, kind = "Button") {
        if (!id) throw new Error(`Cannot retain ${kind} callback`);
        const callback = value => {
            if (disposed) return;
            events.push({ id, value, callback });
            schedule(0);
        };
        callback.id = id;
        callback.pending = () => events.some(event => event.id === id);
        // For an answer the DOM needs before it returns. False while the guest
        // is running or suspended, which a second call would reenter.
        callback.now = value => {
            if (disposed || busy || !ready) return false;
            const guest = getGuest(), bytes = encoder.encode(value);
            const at = guest.perry_web_input_reserve(bytes.length) >>> 0;
            if (!at) return false;
            new Uint8Array(guest.memory.buffer, at, bytes.length).set(bytes);
            busy = true;
            try {
                guest.perry_web_text_invoke(id);
                return true;
            } catch (error) {
                console.error(error);
                return false;
            } finally {
                busy = false;
                schedule(0);
            }
        };
        return callback;
    },
    // What a suspending import returns; the guest of a program that exited meanwhile
    // stays suspended.
    async answer(reply) {
        const value = await reply;
        return state.ended ? new Promise(() => {}) : value;
    },
    reserveInput(length) { return getGuest().perry_web_input_reserve(length); },
    onTerminate(id) { terminators.push(id); },
    onRun() { getGuest().js_set_event_loop_host_driven(1); },
});

// Audio and media events arrive as text on one listener, possibly before `start`.
if (typeof page === "object" && page) page.emit = (id, value) => {
    if (disposed) return;
    events.push({ id, value, callback: { pending: () => false } });
    schedule(0);
};

function schedule(delay) {
    if (!ready || busy || disposed) return;
    clearTimeout(timer);
    timer = setTimeout(pump, Math.min(Math.ceil(delay), 2147483647));
}

function stop(event) {
    if (event?.persisted) return;
    hidden ||= Boolean(event);
    disposed = true;
    clearTimeout(timer);
    removeEventListener("pagehide", stop);
    // A suspended guest is not re-entered: `pump` calls again once it returns.
    if (busy || !ready) return;
    ready = false;
    if (hidden) {
        // `onTerminate` runs now: nothing queued would outlive the page.
        try {
            for (const id of terminators.splice(0)) getGuest().perry_web_callback_invoke(id);
        } catch (error) { console.error(error); }
    }
    for (const element of uiHandles.values()) element._perryCallback = undefined;
    uiHandles.clear();
    events.length = 0;
    try {
        getGuest().perry_web_dispose();
        finish();
    } catch (error) { fail(error); }
}

async function pump() {
    if (disposed || busy) return;
    clearTimeout(timer);
    const guest = getGuest();
    if (!guest.js_event_loop_host_driven()) return stop();
    busy = true;
    woken = false;
    let delay = -1;
    const deadline = performance.now() + 8;
    try {
        do {
            if (events.length) {
                const { id, value, callback } = events.shift();
                if (value === undefined) await invoke(id);
                else if (typeof value !== "string") await invokeControl(id, value);
                else {
                    const bytes = encoder.encode(value);
                    const at = guest.perry_web_input_reserve(bytes.length) >>> 0;
                    // An edit too large for guest memory is undone; the app keeps running.
                    if (at) {
                        new Uint8Array(guest.memory.buffer, at, bytes.length).set(bytes);
                        // Before the invoke: a guest write during it is newer.
                        callback.accepted = value;
                        await invokeText(id);
                    } else {
                        console.error(`Dropped a ${bytes.length}-byte UI text input`);
                        if (!callback.pending()) for (const element of uiHandles.values()) {
                            if (element._perryCallback === callback) element.value = callback.accepted ?? "";
                        }
                    }
                }
            }
            if (!disposed && guest.js_event_loop_host_driven()) delay = await turn();
        } while (events.length && !disposed && guest.js_event_loop_host_driven()
            && performance.now() < deadline);
    } catch (error) {
        disposed = true;
        fail(error);
    } finally {
        busy = false;
        if (disposed || !guest.js_event_loop_host_driven()) stop();
        else if (events.length || page?.queued() || woken) resume.port2.postMessage(null);
        else if (delay >= 0) schedule(delay);
    }
}

function start() {
    // A response, or the page calling a function of the program, needs a turn of its
    // own, also when it comes while one is ending.
    if (page) page.onEvent = () => {
        woken = true;
        schedule(0);
    };
    const guest = getGuest();
    if (!guest.js_event_loop_host_driven()) return;
    invoke = WebAssembly.promising(guest.perry_web_callback_invoke);
    invokeControl = WebAssembly.promising(guest.perry_web_control_invoke);
    invokeText = WebAssembly.promising(guest.perry_web_text_invoke);
    turn = WebAssembly.promising(guest.perry_web_loop_turn);
    return new Promise((resolve, reject) => {
        finish = resolve;
        fail = reject;
        ready = true;
        if (disposed) return stop();
        schedule(0);
    });
}
addEventListener("pagehide", stop);
return { env, start, stop };
