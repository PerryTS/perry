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
        return WebAssembly.compile(await readFile(join(dirname(await realpath(process.argv[1])), wasmFile)));
    }
    const response = await fetch("./" + encodeURIComponent(wasmFile));
    if (!response.ok) throw new Error(wasmFile + ": HTTP " + response.status);
    // compileStreaming rejects any Content-Type but exactly application/wasm, parameters included.
    const type = (response.headers.get("Content-Type") || "").trim().toLowerCase();
    if (type === "application/wasm") return WebAssembly.compileStreaming(response);
    return WebAssembly.compile(await response.arrayBuffer());
}

function now(id) {
    return id === 0 ? BigInt(Date.now()) * 1000000n : BigInt(Math.floor(performance.now() * 1e6));
}

// Resolves after `ms`, or with `true` as soon as `early` (an `arrival`) settles.
function sleep(ms, early) {
    return new Promise(resolve => {
        const timer = setTimeout(() => {
            if (early) early.cancel();
            resolve(false);
        }, ms);
        if (early) early.promise.then(() => {
            clearTimeout(timer);
            resolve(true);
        });
    });
}

// Never start a turn while startup or a previous turn is suspended.
// Even a zero deadline yields to the browser between immediate callbacks.
async function drainHostTurns(guest, answers, state, idle) {
    if (!guest.js_event_loop_host_driven) return;
    const turn = WebAssembly.promising(guest.perry_web_loop_turn);
    while (!state.ended && guest.js_event_loop_host_driven()) {
        // Before the turn: a call from the page while it ends asks for another.
        const arrival = answers.arrival();
        const delay = await turn();
        if (!guest.js_event_loop_host_driven()) return arrival.cancel();
        if (answers.queued()) arrival.cancel();
        else if (delay >= 0 || answers.pending()) {
            await sleep(delay < 0 ? 2147483647 : Math.min(Math.ceil(delay), 2147483647), arrival);
        } else {
            // Only a call from the page can bring more work, and no timer may keep
            // Node alive for it.
            idle();
            await arrival.promise;
        }
    }
}

// `declare function` imports. Each word is a NaN-boxed value; strings, arrays and
// objects cross as copies, and a host object stays here behind a handle. A function
// of the program crosses as a JavaScript function that calls it (`web_ffi.rs`).
function createFfiImports(names, spreadNames, getGuest, answers, state) {
    const view = new DataView(new ArrayBuffer(8));
    const decoder = new TextDecoder("utf-8", { ignoreBOM: true }), encoder = new TextEncoder();
    // The page objects the program holds, by id, and the id of each.
    const held = new Map(), ids = new Map();
    const constants = [undefined, undefined, null, false, true];
    // In the order of the runtime's `ERROR_KIND_*`.
    const errors = [Error, TypeError, RangeError, ReferenceError, SyntaxError];
    // By id, the page's function for a closure of the program and how many of them
    // are uncollected: a closure handed out again after its function was collected,
    // but before the registry said so, gets a second one.
    const functions = new Map(), counts = new Map(), functionIds = new WeakMap();
    const collected = new FinalizationRegistry(id => {
        const count = counts.get(id) - 1;
        if (count) return counts.set(id, count);
        counts.delete(id);
        functions.delete(id);
        if (!state.ended) getGuest().perry_web_ffi_release(id);
    });
    const MARK = "\uFDD0";

    function guestFunction(id, length) {
        const known = functions.get(id)?.deref();
        if (known) return known;
        const fn = function (...args) {
            return callGuest(id, this, args);
        };
        Object.defineProperty(fn, "length", { value: length });
        functions.set(id, new WeakRef(fn));
        counts.set(id, (counts.get(id) ?? 0) + 1);
        functionIds.set(fn, id);
        collected.register(fn, id);
        return fn;
    }

    // The guest may be running below an import, parked between turns, or suspended in
    // a host call. The call nests on its stack each time, because it returns before
    // that stack goes on, and for the same reason it cannot suspend itself.
    function callGuest(id, self, args) {
        if (state.ended) throw new Error("web-runtime: the program has ended");
        const guest = getGuest();
        // Each word is rooted in the frame before the next string is made.
        guest.perry_web_ffi_arguments();
        let word = 0n, ready = false;
        try {
            for (const value of [self, ...args]) guest.perry_web_ffi_argument(encode(value));
            ready = true;
            word = guest.perry_web_ffi_call(id);
        } catch (error) {
            // Id 0 calls nothing; it only closes the frame.
            if (!ready) guest.perry_web_ffi_call(0);
            // The program's own exceptions come as a status: this is its exit or a trap.
            else state.fail(WebAssembly.SuspendError && error instanceof WebAssembly.SuspendError
                ? new Error("web-runtime: a function called by the page cannot wait, as clipboardRead and loadImage do") : error);
            throw error;
        }
        answers.notify();
        switch (guest.perry_web_ffi_status()) {
            case 0: return decode(word);
            case 1: throw decode(word);
            case 2: throw rebuild(JSON.parse(at(word)));
            case 4: return parse(at(word));
            case 5: throw parse(at(word));
            default: throw new TypeError("web-runtime: the program released this function");
        }
    }

    function rebuild({ name, message }) {
        const type = [...errors, EvalError, URIError].find(type => type.name === name) ?? Error;
        const error = new type(message);
        if (error.name !== name) error.name = name;
        return error;
    }

    function revive(key, value) {
        if (typeof value !== "string" || !value.startsWith(MARK)) return value;
        if (value.startsWith(MARK, 1)) return value.slice(1);
        const [id, length] = value.slice(1).split(",");
        return guestFunction(Number(id), Number(length));
    }

    // The runtime's `ERROR_KIND_*` of an error and its message; -1 and the value otherwise.
    function thrown(error) {
        if (!(error instanceof Error)) return [-1, encode(error)];
        return [Math.max(0, errors.findLastIndex(type => error instanceof type)), encode(error.message)];
    }

    // Makes what the host threw catchable by the program.
    function raise(error) {
        // The program's own exceptions, its exit and a trap pass through.
        if (error instanceof Exit || error instanceof WebAssembly.Exception
            || error instanceof WebAssembly.RuntimeError) throw error;
        getGuest().perry_web_ffi_throw(...thrown(error));
    }

    const text = word => at(getGuest().perry_web_ffi_text(word));

    // What `parse` gives for the JSON of the same value, read from the runtime's tape
    // (`json/ffi_tape.rs`): 0 null, 1 false, 2 true, 3 f64, 4 string, 5 function,
    // 6 array, 7 object; integers little-endian.
    function untape(packed) {
        const buffer = getGuest().memory.buffer;
        const data = new DataView(buffer), bytes = new Uint8Array(buffer);
        let p = Number(BigInt.asUintN(32, packed >> 32n));
        const u32 = () => { const n = data.getUint32(p, true); p += 4; return n; };
        const string = () => {
            const n = u32(), start = p;
            p += n;
            return decoder.decode(bytes.subarray(start, p));
        };
        const item = () => {
            switch (bytes[p++]) {
                case 0: return null;
                case 1: return false;
                case 2: return true;
                case 3: { const n = data.getFloat64(p, true); p += 8; return n; }
                case 4: return string();
                case 5: { const id = data.getInt32(p, true), length = data.getUint32(p + 4, true); p += 8; return guestFunction(id, length); }
                case 6: {
                    const list = [];
                    for (let i = 0, n = u32(); i < n; i++) own(list, i, item());
                    return list;
                }
                case 7: {
                    const object = {};
                    for (let n = u32(); n > 0; n--) {
                        const key = string();
                        own(object, key, item());
                    }
                    return object;
                }
            }
        };
        return item();
    }

    // An own data property, as JSON.parse makes it: plain assignment would run an
    // inherited setter (`__proto__`, or one the page added) instead.
    function own(target, key, value) {
        if (key in target) Object.defineProperty(target, key, { value, writable: true, enumerable: true, configurable: true });
        else target[key] = value;
    }

    function parse(json) {
        if (!json) return undefined;
        return json.includes(MARK) ? JSON.parse(json, revive) : JSON.parse(json);
    }

    // The text at a guest `address << 32 | length`.
    function at(packed) {
        const bytes = new Uint8Array(getGuest().memory.buffer, Number(BigInt.asUintN(32, packed >> 32n)), Number(BigInt.asUintN(32, packed)));
        return decoder.decode(bytes);
    }

    function decode(signed) {
        const word = BigInt.asUintN(64, signed);
        const tag = Number(word >> 48n), low = Number(BigInt.asUintN(32, word));
        switch (tag) {
            case 0x7FFC: return constants[low];
            case 0x7FFE: return low | 0;
            case 0x7FF9: case 0x7FFF: return text(word);
            case 0x7FFD: {
                const guest = getGuest();
                const id = guest.perry_web_ffi_page_id(word) >>> 0;
                if (id) return held.get(id);
                const tape = guest.perry_web_ffi_tape(word);
                return tape ? untape(tape) : parse(text(word));
            }
            case 0x7FFA: throw new TypeError("web-runtime: a declare function cannot take a bigint");
            default: view.setBigUint64(0, word); return view.getFloat64(0);
        }
    }

    // Leaves the UTF-8 of `text` in guest memory and returns its length.
    function lend(text) {
        const bytes = encoder.encode(text);
        const at = getGuest().perry_web_ffi_reserve(bytes.length) >>> 0;
        new Uint8Array(getGuest().memory.buffer, at, bytes.length).set(bytes);
        return bytes.length;
    }

    function encode(value) {
        switch (typeof value) {
            case "number":
                if (Number.isNaN(value)) return 0x7FF8000000000000n;
                view.setFloat64(0, value);
                return view.getBigUint64(0);
            case "undefined": return 0x7FFC000000000001n;
            case "boolean": return value ? 0x7FFC000000000004n : 0x7FFC000000000003n;
            case "string":
                lend(value);
                return getGuest().perry_web_ffi_string();
            case "bigint": throw new TypeError("web-runtime: a declare function cannot return a bigint");
        }
        if (value === null) return 0x7FFC000000000002n;
        // The program's own function comes back as itself.
        if (functionIds.has(value)) return getGuest().perry_web_ffi_closure(functionIds.get(value));
        const guest = getGuest();
        if (ids.has(value)) {
            const word = guest.perry_web_ffi_page_object(ids.get(value));
            if (BigInt.asUintN(64, word) !== 0x7FFC000000000001n) return word;
        }
        const word = guest.perry_web_ffi_page_new(), id = guest.perry_web_ffi_page_id(word) >>> 0;
        held.set(id, value);
        ids.set(value, id);
        return word;
    }

    const raising = call => (...args) => {
        let result;
        try {
            result = call(...args);
        } catch (error) {
            if (!state.ended) raise(error);
        }
        // The program exited in a function the page called, whatever the page caught.
        if (state.ended) throw state.error;
        return result;
    };

    // As a native link needs the symbol, a call needs the function: there is no stub.
    const invoke = raising((name, words) => {
        const call = globalThis.__ffiImports?.[name];
        if (typeof call !== "function") throw new TypeError("web-runtime: __ffiImports." + name + " is not a function");
        return encode(call(...words.map(decode)));
    });

    // What the runtime asks about a page object (`web_ffi.rs`).
    const ffi_page = {
        perry_page_string: raising(page => encode(String(held.get(page >>> 0)))),
        // The length of the JSON lent to the guest, or -1 when the value has none.
        perry_page_json: raising(page => {
            const json = JSON.stringify(held.get(page >>> 0));
            return json === undefined ? -1 : lend(json);
        }),
        perry_page_thenable: raising(page => Number(typeof held.get(page >>> 0).then === "function")),
        perry_page_await: raising((page, id) => answers.adopt(Promise.resolve(held.get(page >>> 0)), id)),
        // `web_ffi/members.rs`: what the program reads, asks `in`, calls and iterates.
        perry_page_get: raising((page, key) => encode(held.get(page >>> 0)[decode(key)])),
        perry_page_has: raising((page, key) => Number(decode(key) in held.get(page >>> 0))),
        // `args` is an array of the program's; its words are decoded before anything allocates.
        perry_page_call: raising((page, self, args, construct) => {
            const target = held.get(page >>> 0), list = elements(args).map(decode);
            return encode(construct ? Reflect.construct(target, list) : Reflect.apply(target, decode(self), list));
        }),
        perry_page_iterator: raising(page => {
            const value = held.get(page >>> 0), method = value?.[Symbol.iterator];
            if (typeof method !== "function") throw new TypeError("object is not iterable");
            return encode(Reflect.apply(method, value, []));
        }),
        // 0: no function, 1: a function, 2: a constructor (`Reflect.construct` refuses
        // any other new.target before it calls anything).
        perry_page_kind: page => {
            const value = held.get(page >>> 0);
            if (typeof value !== "function") return 0;
            try { Reflect.construct(Object, [], value); return 2; } catch { return 1; }
        },
        perry_page_release(page) {
            const value = held.get(page >>> 0);
            held.delete(page >>> 0);
            // The page passed it again after the collection, so it has a newer id.
            if (ids.get(value) === page >>> 0) ids.delete(value);
        },
        // Writes `{ id: u32, kind: i32, value: u64 }`, kind -2 for a fulfilled promise.
        perry_page_settled(out) {
            const next = answers.settled();
            if (!next) return 0;
            let outcome;
            try {
                outcome = next.rejected ? thrown(next.value) : [-2, encode(next.value)];
            } catch (error) {
                outcome = thrown(error);
            }
            const memory = new DataView(getGuest().memory.buffer, out >>> 0, 16);
            memory.setUint32(0, next.id, true);
            memory.setInt32(4, outcome[0], true);
            memory.setBigUint64(8, outcome[1], true);
            return 1;
        },
    };

    // A spread call passes one array of the program's holding the arguments.
    const elements = array => Array.from({ length: getGuest().perry_web_ffi_count(array) >>> 0 },
        (_, index) => getGuest().perry_web_ffi_element(array, index));
    const imports = (list, words) => Object.fromEntries(list.map(name => [name, (...args) => invoke(name, words(args))]));
    return { ffi: imports(names, args => args), ffi_spread: imports(spreadNames, ([array]) => elements(array)), ffi_page };
}

async function run() {
    if (!WebAssembly.Suspending || !WebAssembly.promising) {
        throw new Error("This page needs a newer browser: Chrome or Edge 137 or later, Firefox 153 or later, "
            + "or Safari 27 or later. It relies on WebAssembly JavaScript Promise Integration (JSPI).");
    }
    const module = await load();
    let instance;
    // Memory growth detaches the old buffer, including across suspended calls.
    const memory = () => new DataView(instance.exports.memory.buffer);
    const bytes = (p, n) => new Uint8Array(instance.exports.memory.buffer, p, n);
    const argv = [wasmFile, ...(browser ? [] : process.argv.slice(2))]
        .map(arg => new TextEncoder().encode(arg + "\0"));
    const decoders = [null, new TextDecoder(), new TextDecoder()];
    const page = browser ? createPageHost() : null;
    await page?.ready;
    // What answers the program's requests: the page, or Node where it can.
    const answers = page ?? createNodeHost();
    const environment = answers.environment().map(entry => new TextEncoder().encode(entry + "\0"));
    // `fail` ends a program that exited or trapped in a function the page called, where
    // none of its own stacks may be left to report it.
    const state = { ended: false, error: null, fail: null };
    const failed = new Promise((_, reject) => {
        state.fail = error => {
            Object.assign(state, { ended: true, error });
            reject(error);
            answers.notify();
        };
    });
    const lines = [null, "", ""];
    // devtools takes whole messages: hold an unfinished line back.
    function log(fd, text, end) {
        lines[fd] += text;
        const at = end ? lines[fd].length : lines[fd].lastIndexOf("\n");
        if (at < 0 || !lines[fd]) return;
        const done = lines[fd].slice(0, at);
        lines[fd] = lines[fd].slice(at + 1);
        console[fd === 1 ? "log" : "error"](end ? done.replace(/\n$/, "") : done);
    }
    function flush() {
        if (browser) for (const fd of [1, 2]) log(fd, decoders[fd].decode(), true);
    }
    function strings(list, ptrs, buf) {
        for (const item of list) {
            memory().setUint32(ptrs, buf, true);
            bytes(buf, item.length).set(item);
            ptrs += 4;
            buf += item.length;
        }
        return 0;
    }
    function sizes(list, count, size) {
        memory().setUint32(count, list.length, true);
        memory().setUint32(size, list.reduce((sum, item) => sum + item.length, 0), true);
        return 0;
    }
    const chunks = (iovs, count) => Array.from({ length: count }, (_, i) =>
        bytes(memory().getUint32(iovs + 8 * i, true), memory().getUint32(iovs + 8 * i + 4, true)));

    // WASI subscriptions are 48 bytes and events 32 bytes. Return the earliest
    // clock event, or report an unavailable descriptor without blocking the page.
    async function poll(input, events, count, written) {
        if (!count) return INVAL;
        const view = memory();
        let wait = Infinity, token, kind, slack = 0n;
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
                slack = view.getBigUint64(p + 32, true);
            }
        }
        while (wait > 0) {
            const delay = Math.min(wait, 2147483647);
            // A response or a call from the page cuts the event loop's park short; the guest
            // parks with a nonzero clock precision. A sleep (zero precision) lasts its full time.
            if (await sleep(delay, slack !== 0n && answers.arrival())) break;
            wait -= delay;
        }
        // A program that exited meanwhile never resumes.
        if (state.ended) await new Promise(() => {});
        const result = memory();
        bytes(events, 32).fill(0);
        result.setBigUint64(events, token, true);
        result.setUint16(events + 8, kind === 0 ? 0 : BADF, true);
        result.setUint8(events + 10, kind);
        result.setUint32(written, 1, true);
        return 0;
    }

    const wasi = {
        args_sizes_get: (count, size) => sizes(argv, count, size),
        args_get: (ptrs, buf) => strings(argv, ptrs, buf),
        environ_sizes_get: (count, size) => sizes(environment, count, size),
        environ_get: (ptrs, buf) => strings(environment, ptrs, buf),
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
            let total = 0, text = "";
            for (const data of chunks(iovs, count)) {
                if (browser) text += decoders[fd].decode(data, { stream: true });
                else (fd === 1 ? process.stdout : process.stderr).write(data.slice());
                total += data.length;
            }
            if (browser) log(fd, text);
            memory().setUint32(written, total, true);
            return 0;
        },
        fd_fdstat_get(fd, p) {
            if (fd < 0 || fd > 2) return BADF;
            bytes(p, 24).fill(0);
            // A character device without seek rights is what `isatty` reads as a terminal.
            if (!browser && process.getBuiltinModule("node:tty").isatty(fd)) memory().setUint8(p, 2);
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
    const { fd_read, fd_write } = wasi;
    wasi.fd_write = (fd, iovs, count, written) => {
        if (fd !== PAGE_FD) return fd_write(fd, iovs, count, written);
        const request = new Uint8Array(chunks(iovs, count).flatMap(data => [...data]));
        if (!answers.write(request)) return BADF;
        memory().setUint32(written, request.length, true);
        return 0;
    };
    wasi.fd_read = (fd, iovs, count, written) => {
        if (fd !== PAGE_FD) return fd_read(fd, iovs, count, written);
        let total = 0;
        for (const into of chunks(iovs, count)) total += answers.read(into);
        memory().setUint32(written, total, true);
        return 0;
    };
    const dom = browser && typeof createPerryDomSession === "function"
        ? createPerryDomSession(() => instance.exports, page, state) : null;
    const declared = [], spread = [];
    for (const imp of WebAssembly.Module.imports(module)) {
        if (imp.module === "env" && dom && Object.hasOwn(dom.env, imp.name)) continue;
        if (imp.module === "ffi" || imp.module === "ffi_spread") {
            (imp.module === "ffi" ? declared : spread).push(imp.name);
            continue;
        }
        if (imp.module === "ffi_page") continue;
        if (imp.module !== "wasi_snapshot_preview1") {
            throw new Error("Unsupported web-runtime import: " + imp.module + "." + imp.name);
        }
        if (!Object.hasOwn(wasi, imp.name)) wasi[imp.name] = () => NOSYS;
    }
    try {
        const ffi = createFfiImports(declared, spread, () => instance.exports, answers, state);
        instance = await WebAssembly.instantiate(module, { wasi_snapshot_preview1: wasi, env: dom?.env, ...ffi });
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
        const main = async () => {
            await WebAssembly.promising(instance.exports._start)();
            if (dom) await dom.start();
            else await drainHostTurns(instance.exports, answers, state, () => {
                flush();
                exited(instance.exports.js_process_pending_exit_code?.() ?? 0);
            });
        };
        await Promise.race([main(), failed]);
        return 0;
    } catch (error) {
        state.ended = true;
        if (error instanceof Exit) return error.code;
        throw error;
    } finally {
        dom?.stop();
        answers.dispose();
        flush();
    }
}

function exited(code) {
    if (browser) document.documentElement.dataset.exitCode = String(code);
    else process.exitCode = code;
}

run().then(exited).catch(error => {
    if (browser) output.append(String(error));
    exited(1);
    console.error(error.setup ? error.message : error);
});
