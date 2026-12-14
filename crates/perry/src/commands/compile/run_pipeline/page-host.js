
// What the program asks its host (`perry_runtime::web_host`): the program writes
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

// Node has no page, but its time zone and CPU are still the host's. Every other
// request is refused, as on a host with no channel at all. The environment
// carries `TZ` only when the host set it.
function createNodeHost() {
    const operations = {
        1: zoneOffset,
        19: () => new TextEncoder().encode(zoneName()),
        20: () => new TextEncoder().encode(process.arch),
    };
    return {
        environment: () => process.env.TZ === undefined ? [] : ["TZ=" + process.env.TZ],
        ...replyChannel(request => operations[request[0]]?.(request.subarray(1)) ?? null),
    };
}

function createPageHost() {
    const encoder = new TextEncoder(), decoder = new TextDecoder();
    const requests = new Map();
    let events = [], waiting = [];

    const u32 = n => new Uint8Array([n, n >>> 8, n >>> 16, n >>> 24]);
    const string = value => {
        const data = typeof value === "string" ? encoder.encode(value) : value;
        return [u32(data.length), data];
    };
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
        return { next, bytes, text: () => decoder.decode(bytes()), byte: () => data[at++], rest: () => data.slice(at) };
    }

    function push(id, kind, parts) {
        if (!requests.has(id)) return;
        if (kind > 1) requests.delete(id);
        events.push({ id, data: concat([u32(id), new Uint8Array([kind]), ...parts]) });
        for (const wake of waiting.splice(0)) wake();
        host.onEvent?.();
    }

    async function start(data) {
        const input = reader(data);
        const id = input.next(), method = input.text(), url = input.text(), redirect = input.text();
        const headers = [];
        for (let n = input.next(); n > 0; --n) headers.push([input.text(), input.text()]);
        const body = input.byte() ? input.rest() : undefined;
        const controller = new AbortController();
        requests.set(id, controller);
        try {
            const response = await fetch(url, { method, headers, body, redirect, signal: controller.signal });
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
            push(id, 3, [encoder.encode(String(error?.message ?? error))]);
        }
    }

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

    // Only Android browsers name a model and only Chromium names the CPU, both
    // asynchronously: ask up front.
    let model = "", arch = "";
    const ready = navigator.userAgentData?.getHighEntropyValues?.(["model", "architecture", "bitness"])
        .then(values => {
            model = values.model;
            // Named as Node's `process.arch` does.
            if (values.architecture === "arm" && values.bitness === "64") arch = "arm64";
        }, () => {});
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
        6: data => { start(data); },
        7: data => {
            const id = reader(data).next();
            requests.get(id)?.abort();
            requests.delete(id);
            events = events.filter(event => event.id !== id);
        },
        8: () => events.shift()?.data,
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
        20: () => encoder.encode(arch),
    };

    const host = {
        ready,
        onEvent: null,
        environment: () => ["TZ=" + zoneName(), "LANG=" + navigator.language],
        ...replyChannel(request => operations[request[0]]?.(request.subarray(1)) ?? new Uint8Array(0)),
        pending: () => requests.size > 0 || events.length > 0,
        queued: () => events.length > 0,
        arrival: () => new Promise(resolve => waiting.push(resolve)),
    };
    return host;
}
