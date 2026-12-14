// The generated page and the Node smoke test use the same Preview 1 imports.
const wasmFile = __PERRY_WASM_FILE__;
const browser = typeof document !== "undefined";
const output = browser && document.getElementById("output");
const BADF = 8, INVAL = 28, NOSYS = 52;

class Exit {
    constructor(code) { this.code = code; }
}

async function load() {
    if (!browser) {
        const { readFile, realpath } = await import("node:fs/promises");
        const { dirname, join } = await import("node:path");
        return readFile(join(dirname(await realpath(process.argv[1])), wasmFile));
    }
    const response = await fetch("./" + encodeURIComponent(wasmFile));
    if (!response.ok) throw new Error(wasmFile + ": HTTP " + response.status);
    return response.arrayBuffer();
}

function now(id) {
    return id === 0 ? BigInt(Date.now()) * 1000000n : BigInt(Math.floor(performance.now() * 1e6));
}

// Never re-enter a guest while its startup or a previous turn is suspended.
// Even a zero deadline yields to the browser between immediate callbacks.
async function drainHostTurns(guest) {
    if (!guest.js_event_loop_host_driven?.()) return;
    const turn = WebAssembly.promising(guest.perry_web_loop_turn);
    do {
        const delay = await turn();
        if (delay < 0 || !guest.js_event_loop_host_driven()) return;
        await new Promise(resolve => setTimeout(resolve, Math.min(Math.ceil(delay), 2147483647)));
    } while (guest.js_event_loop_host_driven());
}

async function run() {
    if (!WebAssembly.Suspending || !WebAssembly.promising) {
        throw new Error("web-runtime requires WebAssembly JavaScript Promise Integration (JSPI).");
    }
    const module = await WebAssembly.compile(await load());
    let instance;
    // Memory growth detaches the old buffer, including across suspended calls.
    const memory = () => new DataView(instance.exports.memory.buffer);
    const bytes = (p, n) => new Uint8Array(instance.exports.memory.buffer, p, n);
    const argv = [wasmFile, ...(browser ? [] : process.argv.slice(2))]
        .map(arg => new TextEncoder().encode(arg + "\0"));
    const decoders = [null, new TextDecoder(), new TextDecoder()];

    // WASI subscriptions are 48 bytes and events 32 bytes. Return the earliest
    // clock event, or report an unavailable descriptor without blocking the page.
    async function poll(input, events, count, written) {
        if (!count) return INVAL;
        const view = memory();
        let wait = Infinity, token, kind;
        for (let i = 0; i < count; ++i) {
            const p = input + 48 * i;
            const tag = view.getUint8(p + 8);
            if (tag > 2) return INVAL;
            let ms = 0;
            if (tag === 0) {
                let ns = view.getBigUint64(p + 24, true);
                if (view.getUint16(p + 40, true) & 1) ns -= now(view.getUint32(p + 16, true));
                ms = Math.max(0, Math.ceil(Number(ns) / 1e6));
            }
            if (ms < wait) {
                wait = ms;
                token = view.getBigUint64(p, true);
                kind = tag;
            }
        }
        while (wait > 0) {
            const delay = Math.min(wait, 2147483647);
            await new Promise(resolve => setTimeout(resolve, delay));
            wait -= delay;
        }
        const result = memory();
        bytes(events, 32).fill(0);
        result.setBigUint64(events, token, true);
        result.setUint16(events + 8, kind === 0 ? 0 : BADF, true);
        result.setUint8(events + 10, kind);
        result.setUint32(written, 1, true);
        return 0;
    }

    const wasi = {
        args_sizes_get(count, size) {
            memory().setUint32(count, argv.length, true);
            memory().setUint32(size, argv.reduce((sum, arg) => sum + arg.length, 0), true);
            return 0;
        },
        args_get(ptrs, buf) {
            for (const arg of argv) {
                memory().setUint32(ptrs, buf, true);
                bytes(buf, arg.length).set(arg);
                ptrs += 4;
                buf += arg.length;
            }
            return 0;
        },
        environ_sizes_get(count, size) {
            memory().setUint32(count, 0, true);
            memory().setUint32(size, 0, true);
            return 0;
        },
        environ_get: () => 0,
        clock_time_get(id, precision, p) { memory().setBigUint64(p, now(id), true); return 0; },
        clock_res_get(id, p) { memory().setBigUint64(p, id === 0 ? 1000000n : 1000n, true); return 0; },
        poll_oneoff: new WebAssembly.Suspending(poll),
        random_get(p, n) {
            const buf = bytes(p, n);
            for (let i = 0; i < n; i += 65536) crypto.getRandomValues(buf.subarray(i, i + 65536));
            return 0;
        },
        fd_write(fd, iovs, count, written) {
            if (fd !== 1 && fd !== 2) return BADF;
            const view = memory();
            let total = 0;
            for (let i = 0; i < count; ++i) {
                const addr = iovs + 8 * i;
                const data = bytes(view.getUint32(addr, true), view.getUint32(addr + 4, true));
                if (browser) output.append(decoders[fd].decode(data, { stream: true }));
                else (fd === 1 ? process.stdout : process.stderr).write(data.slice());
                total += data.length;
            }
            view.setUint32(written, total, true);
            return 0;
        },
        fd_fdstat_get(fd, p) {
            if (fd < 0 || fd > 2) return BADF;
            bytes(p, 24).fill(0);
            memory().setUint8(p, 2);
            memory().setBigUint64(p + 8, fd === 0 ? READ : WRITE, true);
            return 0;
        },
        fd_read(fd, iovs, count, written) {
            if (fd !== 0) return BADF;
            memory().setUint32(written, 0, true);
            return 0;
        },
        fd_close: () => 0,
        sched_yield: () => 0,
        proc_exit(code) { throw new Exit(code); },
    };
    const { fs, preopens, host } = await hostFs(browser);
    const files = createWasiFs(fs, preopens, memory, bytes);
    // Descriptors 0..2 keep the stdio handlers above.
    for (const [name, call] of Object.entries(files.imports)) {
        const stdio = wasi[name];
        wasi[name] = stdio ? (fd, ...args) => (fd < 3 ? stdio : call)(fd, ...args) : call;
    }
    const dom = browser && typeof createPerryDomSession === "function"
        ? createPerryDomSession(() => instance.exports) : null;
    for (const imp of WebAssembly.Module.imports(module)) {
        if (imp.module === "env" && dom && Object.hasOwn(dom.env, imp.name)) continue;
        if (imp.module !== "wasi_snapshot_preview1") {
            throw new Error("Unsupported web-runtime import: " + imp.module + "." + imp.name);
        }
        if (!Object.hasOwn(wasi, imp.name)) wasi[imp.name] = () => NOSYS;
    }
    try {
        instance = await WebAssembly.instantiate(module, { wasi_snapshot_preview1: wasi, env: dom?.env });
        // Preview 1 has no working directory and libc starts at "/".
        // crt1 calls the constructors itself, so wasm-ld wraps no export in
        // them: chdir and malloc run bare, and libc finds preopens on demand.
        const cwd = host && instance.exports.chdir && files.guestPath(process.cwd());
        if (cwd) {
            const path = new TextEncoder().encode(cwd + "\0");
            const p = instance.exports.malloc(path.length);
            bytes(p, path.length).set(path);
            if (instance.exports.chdir(p) !== 0) {
                throw setupError("web-runtime: cannot enter the working directory " + cwd);
            }
        }
        await WebAssembly.promising(instance.exports._start)();
        if (dom) await dom.start();
        else await drainHostTurns(instance.exports);
        return 0;
    } catch (error) {
        if (error instanceof Exit) return error.code;
        throw error;
    } finally {
        dom?.stop();
        if (browser) output.append(decoders[1].decode(), decoders[2].decode());
    }
}

run().then(code => {
    if (browser) document.documentElement.dataset.exitCode = String(code);
    else process.exitCode = code;
}).catch(error => {
    if (browser) {
        output.append(String(error));
        document.documentElement.dataset.exitCode = "1";
    } else {
        process.exitCode = 1;
    }
    console.error(error.setup ? error.message : error);
});
