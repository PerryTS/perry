// finished() is an 'error' listener: without another one the error is handled.
import { Duplex, finished, PassThrough, Readable, Writable } from "node:stream";

const report = (name: string) => (error?: any) => console.log(name, error?.name, error?.message);
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const passed = new PassThrough();
finished(passed, report("destroy:"));
console.log("listeners:", passed.listenerCount("error"));
passed.destroy(new Error("one"));
await sleep(5);

const readable = new Readable({ read() { this.destroy(new Error("two")); } });
finished(readable, report("read:"));
readable.resume();
await sleep(5);

const writable = new Writable({ write(_chunk, _encoding, callback) { callback(new Error("three")); } });
finished(writable, report("write:"));
writable.write("x");
await sleep(5);

const side = new Duplex({ read() {}, write(_chunk, _encoding, callback) { callback(new Error("four")); } });
finished(side, { readable: false }, report("one side:"));
side.write("x");
await sleep(5);

const emitted = new PassThrough();
finished(emitted, report("emitted:"));
emitted.emit("error", new Error("five"));
emitted.emit("error", new Error("six"));
await sleep(5);

const both = new PassThrough();
both.on("error", (error) => console.log("own listener:", error.message));
finished(both, report("both:"));
both.destroy(new Error("seven"));
await sleep(5);

const fine = new PassThrough();
finished(fine, report("no error:"));
fine.end("x");
fine.resume();
