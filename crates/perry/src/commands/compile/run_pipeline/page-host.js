
// What only a browser page can answer (`perry_runtime::web_host`): the program writes
// a request to one descriptor and reads the reply from it.
const PAGE_FD = 0x70657272;

// `answer` returns a request's reply, or null when this host does not serve it.
// The program then reads the reply in pieces.
function replyChannel(answer) {
    let reply = new Uint8Array(0);
    return {
        write(request) {
            const data = answer(request);
            reply = data ?? new Uint8Array(0);
            return Boolean(data);
        },
        read(into) {
            const n = Math.min(into.length, reply.length);
            into.set(reply.subarray(0, n));
            reply = reply.subarray(n);
            return n;
        },
    };
}

function zoneName() {
    return Intl.DateTimeFormat().resolvedOptions().timeZone;
}

function zoneOffset(data) {
    const ms = Number(new DataView(data.buffer, data.byteOffset).getBigInt64(0, true)) * 1000;
    let date = new Date(ms), seconds;
    if (data[8]) {
        // `ms` is a wall clock: read its fields back as local time.
        const wall = date;
        date = new Date(2000, 0, 1);
        date.setFullYear(wall.getUTCFullYear(), wall.getUTCMonth(), wall.getUTCDate());
        date.setHours(wall.getUTCHours(), wall.getUTCMinutes(), wall.getUTCSeconds());
        seconds = (ms - date.getTime()) / 1000;
    } else {
        // From the calendar fields: `getTimezoneOffset` drops the seconds that
        // historical zones have.
        const wall = new Date(0);
        wall.setUTCFullYear(date.getFullYear(), date.getMonth(), date.getDate());
        wall.setUTCHours(date.getHours(), date.getMinutes(), date.getSeconds());
        seconds = (wall.getTime() - ms) / 1000;
    }
    return new Uint8Array(new Int32Array([seconds]).buffer);
}

// Node has no page, but its time zone and `fetch` are still the host's. Every
// other request is refused, as on a host with no channel at all. The environment
// carries `TZ` only when the host set it.
function createNodeHost() {
    // Node's own fetch serves these. A relative URL or any other scheme is declined,
    // and the program rejects it as Node does.
    const served = ["http:", "https:", "data:", "blob:"];
    const fetching = createFetch(url => URL.canParse(url) && served.includes(new URL(url).protocol));
    const operations = {
        1: zoneOffset,
        19: () => new TextEncoder().encode(zoneName()),
        ...fetching.operations,
    };
    return {
        environment: () => process.env.TZ === undefined ? [] : ["TZ=" + process.env.TZ],
        ...replyChannel(request => operations[request[0]]?.(request.subarray(1)) ?? null),
        pending: fetching.pending,
        queued: fetching.queued,
        arrival: fetching.arrival,
        adopt: fetching.adopt,
        settled: fetching.settled,
        notify: fetching.notify,
        dispose: fetching.dispose,
    };
}

function u32(n) {
    return new Uint8Array([n, n >>> 8, n >>> 16, n >>> 24]);
}
function string(value) {
    const data = typeof value === "string" ? new TextEncoder().encode(value) : value;
    return [u32(data.length), data];
}
function concat(parts) {
    const out = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
    let at = 0;
    for (const part of parts) {
        out.set(part, at);
        at += part.length;
    }
    return out;
}
// A cursor over one request.
function reader(data) {
    const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
    let at = 0;
    const next = () => view.getUint32((at += 4) - 4, true);
    const bytes = () => {
        const length = next();
        return data.subarray(at, at += length);
    };
    return { next, bytes, text: () => new TextDecoder().decode(bytes()), byte: () => data[at++], rest: () => data.slice(at) };
}

// The program's `fetch`, served by the page or by Node: start, abort and the
// events received, plus what the host loop needs to wait for them.
// `resolves` declines a URL this host cannot send.
function createFetch(resolves, onEvent) {
    const requests = new Map();
    let events = [], waiting = [], awaited = 0, settled = [];

    function notify() {
        for (const wake of waiting.splice(0)) wake();
        onEvent?.();
    }

    function push(id, kind, parts) {
        if (!requests.has(id)) return;
        if (kind > 1) requests.delete(id);
        events.push({ id, data: concat([u32(id), new Uint8Array([kind]), ...parts]) });
        notify();
    }

    async function send(id, url, options) {
        try {
            const response = await fetch(url, options);
            const head = new Uint8Array([response.status, response.status >> 8,
                response.body ? 1 : 0, response.redirected ? 1 : 0, response.type === "cors" ? 1 : 0]);
            push(id, 0, [head, ...string(response.statusText), ...string(response.url),
                ...[...response.headers].flatMap(([name, value]) => [...string(name), ...string(value)])]);
            const stream = response.body?.getReader();
            while (stream) {
                const { done, value } = await stream.read();
                if (done) break;
                push(id, 1, [value]);
            }
            push(id, 2, []);
        } catch (error) {
            // Node names the system error in `cause`; a browser only says the fetch failed.
            const cause = error?.cause;
            push(id, 3, [new Uint8Array([cause ? 1 : 0]), ...string(cause?.code ?? ""), ...string(cause?.syscall ?? ""),
                new TextEncoder().encode(String((cause ?? error)?.message ?? error))]);
        }
    }

    return {
        operations: {
            6: data => {
                const input = reader(data);
                const id = input.next(), method = input.text(), url = input.text(), redirect = input.text();
                const headers = [];
                for (let n = input.next(); n > 0; --n) headers.push([input.text(), input.text()]);
                const body = input.byte() ? input.rest() : undefined;
                if (!resolves(url)) return null;
                const controller = new AbortController();
                requests.set(id, controller);
                send(id, url, { method, headers, body, redirect, signal: controller.signal });
                return new Uint8Array(0);
            },
            7: data => {
                const id = reader(data).next();
                requests.get(id)?.abort();
                requests.delete(id);
                events = events.filter(event => event.id !== id);
            },
            8: () => events.shift()?.data,
        },
        // A page promise the program awaits; `settled` hands over one outcome a call.
        adopt(promise, id) {
            ++awaited;
            const settle = rejected => value => {
                --awaited;
                settled.push({ id, rejected, value });
                notify();
            };
            promise.then(settle(false), settle(true));
        },
        settled: () => settled.shift(),
        pending: () => requests.size > 0 || events.length > 0 || awaited > 0 || settled.length > 0,
        queued: () => events.length > 0 || settled.length > 0,
        // Resolves at the next event; `cancel` withdraws a wait that ended another way.
        arrival() {
            let wake;
            const promise = new Promise(resolve => { wake = resolve; });
            waiting.push(wake);
            return { promise, cancel: () => waiting.includes(wake) && waiting.splice(waiting.indexOf(wake), 1) };
        },
        notify,
        // The program is over: end what it started.
        dispose() {
            for (const controller of requests.values()) controller.abort();
            requests.clear();
            events = [];
        },
    };
}

function createPageHost() {
    const encoder = new TextEncoder(), decoder = new TextDecoder();
    const fetching = createFetch(() => true, () => host.onEvent?.());

    // Storage can be refused (privacy modes) or full; the program keeps its own copy.
    function storage(change) {
        try {
            return change(localStorage);
        } catch (error) {
            console.error("web-runtime: localStorage: " + error.message);
        }
    }

    // `perry/system`, as the legacy web runtime answers it.
    const vibrations = {
        success: 50, error: [50, 80, 50], warning: [30, 50, 30],
        light: 10, medium: 20, heavy: 40, click: 10, selection: 10,
        directionUp: 15, directionDown: 15, start: 25, stop: 25,
    };
    function deviceIdiom() {
        if (!matchMedia("(pointer: coarse)").matches) return "desktop";
        return Math.min(innerWidth || 0, screen.width || Infinity) < 600 ? "phone" : "pad";
    }
    function share(data) {
        const input = reader(data), url = input.text(), title = input.text();
        if (navigator.share) navigator.share(title ? { url, title } : { url }).catch(() => {});
        else navigator.clipboard?.writeText(url).catch(() => {});
    }
    function notify(data) {
        const input = reader(data), title = input.text(), body = input.text();
        if (!("Notification" in window)) return;
        const show = () => new Notification(title, { body });
        if (Notification.permission === "granted") show();
        else Notification.requestPermission().then(permission => permission === "granted" && show());
    }

    // Only Android browsers name a model, and only asynchronously: ask up front.
    let model = "";
    const ready = navigator.userAgentData?.getHighEntropyValues?.(["model"])
        .then(values => { model = values.model; }, () => {});
    const audio = createPageAudio({ emit: (listener, event) => host.emit?.(listener, event) });

    const operations = {
        1: zoneOffset,
        2: () => storage(store => concat(Object.keys(store)
            .flatMap(key => [...string(key), ...string(store.getItem(key))]))),
        3: data => storage(store => {
            const input = reader(data);
            store.setItem(input.text(), input.text());
        }),
        4: data => storage(store => store.removeItem(reader(data).text())),
        5: () => storage(store => store.clear()),
        ...fetching.operations,
        9: data => { window.open(reader(data).text(), "_blank"); },
        10: () => new Uint8Array([matchMedia("(prefers-color-scheme: dark)").matches ? 1 : 0]),
        11: () => encoder.encode(deviceIdiom()),
        12: data => { navigator.vibrate?.(vibrations[reader(data).text()] ?? 10); },
        13: share,
        14: notify,
        15: () => encoder.encode(navigator.language),
        16: () => encoder.encode(model || navigator.userAgentData?.platform || navigator.platform),
        17: data => encoder.encode(audio.ask(decoder.decode(data))),
        18: () => audio.recorded(),
    };

    const host = {
        ready,
        onEvent: null,
        environment: () => ["TZ=" + zoneName(), "LANG=" + navigator.language],
        ...replyChannel(request => operations[request[0]]?.(request.subarray(1)) ?? new Uint8Array(0)),
        pending: fetching.pending,
        queued: fetching.queued,
        arrival: fetching.arrival,
        adopt: fetching.adopt,
        settled: fetching.settled,
        notify: fetching.notify,
        dispose: fetching.dispose,
    };
    return host;
}
