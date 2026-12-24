// A 'readable' listener added after an empty stream ended gets the event the
// stream had nobody to give to, and then 'end'.
import { Readable, PassThrough } from "node:stream";

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const watch = (name: string, stream: any) => stream.on("end", () => console.log(name, "end"));

const reads: any = new Readable({ read() {} });
watch("reads", reads);
reads.push(null);
await wait(5);
reads.on("readable", () => console.log("reads", reads.read()));
process.nextTick(() => console.log("tick"));
await wait(5);

const ignores: any = new Readable({ read() {} });
watch("ignores", ignores);
ignores.push(null);
await wait(5);
ignores.on("readable", () => console.log("ignores"));
ignores.on("readable", () => console.log("ignores twice"));
await wait(5);

const through: any = new PassThrough();
watch("through", through);
through.end();
await wait(5);
through.on("readable", () => console.log("through", through.read()));
await wait(5);

const ended: any = new Readable({ read() {} });
watch("ended", ended);
ended.push(null);
ended.read();
await wait(5);
ended.on("readable", () => console.log("ended: not reached"));
await wait(5);

const destroyed: any = new Readable({ read() {} });
watch("destroyed", destroyed);
destroyed.push(null);
await wait(5);
destroyed.destroy();
await wait(5);
destroyed.on("readable", () => console.log("destroyed: not reached"));
await wait(5);

const destroyedLater: any = new Readable({ read() {} });
watch("destroyed later", destroyedLater);
destroyedLater.push(null);
await wait(5);
destroyedLater.on("readable", () => console.log("destroyed later: not reached"));
destroyedLater.destroy();
await wait(5);
console.log("done");
