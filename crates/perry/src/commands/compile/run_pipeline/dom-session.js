// Imported callbacks carry registry IDs. Queue them until the guest has
// unwound, including when a timer or another callback suspends in JSPI.
const events = [];
const detached = [];
let timer, busy = false, disposed = false, ready = false;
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
        return callback;
    },
    onRun() { getGuest().js_set_event_loop_host_driven(1); },
});

const observer = new MutationObserver(records => {
    const removed = records.flatMap(record => Array.from(record.removedNodes));
    if (!removed.length) return;
    for (const [handle, element] of uiHandles) {
        if (element._perryCallback && !element.isConnected && removed.some(node => node.contains(element))) {
            detached.push(element._perryCallback.id);
            element._perryCallback = undefined;
            uiHandles.delete(handle);
        }
    }
    if (detached.length) schedule(0);
});

function schedule(delay) {
    if (!ready || busy || disposed) return;
    clearTimeout(timer);
    timer = setTimeout(pump, Math.min(Math.ceil(delay), 2147483647));
}

function stop(event) {
    if (event?.persisted) return;
    disposed = true;
    clearTimeout(timer);
    observer.disconnect();
    removeEventListener("pagehide", stop);
    if (busy || !ready) return;
    ready = false;
    for (const element of uiHandles.values()) element._perryCallback = undefined;
    uiHandles.clear();
    events.length = detached.length = 0;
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
    let delay = -1;
    const deadline = performance.now() + 8;
    try {
        do {
            while (detached.length) guest.perry_web_callback_release(detached.pop());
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
        else if (events.length || detached.length) resume.port2.postMessage(null);
        else if (delay >= 0) schedule(delay);
    }
}

function start() {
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
        observer.observe(document.body, { childList: true, subtree: true });
        schedule(0);
    });
}
addEventListener("pagehide", stop);
return { env, start, stop };
