// A destination that errors cancels the source of a pipe that waits for its
// next chunk.
const source = (name: string) => new ReadableStream({ cancel(reason) { console.log(name, "cancelled:", String(reason)); } });
const settle = () => new Promise((done) => setTimeout(done, 5));

const piped = source("pipeThrough").pipeThrough(new TransformStream());
await settle();
await piped.cancel("enough");
await settle();

let controller: any;
const failing = new WritableStream({ start(c) { controller = c; } });
const pipe = source("pipeTo").pipeTo(failing).catch((e) => console.log("pipeTo rejects", e.message));
await settle();
controller.error(new Error("sink"));
await pipe;

const kept = source("preventCancel");
const other = new WritableStream({ start(c) { controller = c; } });
const second = kept.pipeTo(other, { preventCancel: true }).catch((e) => console.log("rejects", e.message, kept.locked));
await settle();
controller.error(new Error("sink"));
await second;
await kept.cancel("by hand");
