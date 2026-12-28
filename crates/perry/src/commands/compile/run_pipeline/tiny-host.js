// The module prints constant text: every write is one whole console line.
const wasmFile = __PERRY_WASM_FILE__;
const browser = typeof document !== "undefined";
let memory;

function fd_write(fd, iovec, _count, written) {
    const view = new DataView(memory.buffer);
    const length = view.getUint32(iovec + 4, true);
    const line = new Uint8Array(memory.buffer, view.getUint32(iovec, true), length);
    if (browser) {
        const text = new TextDecoder("utf-8", { ignoreBOM: true }).decode(line.subarray(0, -1));
        console[fd === 1 ? "log" : "error"](text);
    } else {
        (fd === 1 ? process.stdout : process.stderr).write(line.slice());
    }
    view.setUint32(written, length, true);
    return 0;
}

async function load() {
    if (!browser) {
        const { readFile } = await import("node:fs/promises");
        return readFile(new URL(encodeURIComponent(wasmFile), import.meta.url));
    }
    const response = await fetch("./" + encodeURIComponent(wasmFile));
    if (!response.ok) throw new Error(wasmFile + ": HTTP " + response.status);
    return response.arrayBuffer();
}

function exited(code) {
    if (browser) document.documentElement.dataset.exitCode = String(code);
    else process.exitCode = code;
}

try {
    const { instance } = await WebAssembly.instantiate(await load(), { wasi_snapshot_preview1: { fd_write } });
    memory = instance.exports.memory;
    instance.exports._start();
    exited(0);
} catch (error) {
    if (browser) document.getElementById("output").append(String(error));
    exited(1);
    console.error(error);
}
