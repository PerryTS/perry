// The web streams `toWeb` makes, in a program that never names their classes.
import { PassThrough, Readable, Writable } from "node:stream";

const readable: any = Readable.toWeb(Readable.from(["a"]));
console.log(readable.locked, typeof readable.tee, typeof readable.pipeTo, Object.prototype.toString.call(readable));
const reader = readable.getReader();
console.log(readable.locked, typeof reader.releaseLock, (await reader.read()).value);
const writable: any = Writable.toWeb(new PassThrough());
console.log(writable.locked, typeof writable.abort, Object.prototype.toString.call(writable));
