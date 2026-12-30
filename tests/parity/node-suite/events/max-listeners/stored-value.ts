// `getMaxListeners` returns what `_maxListeners` holds, of any type.
import { EventEmitter, getMaxListeners } from "node:events";
import { Readable } from "node:stream";

const emitter: any = new EventEmitter();
emitter._maxListeners = "many";
const a = emitter.getMaxListeners();
console.log(typeof a, typeof a === "number", a + 1);

class Fielded extends EventEmitter {
  _maxListeners: any = "field";
}
const b = new Fielded().getMaxListeners();
console.log(typeof b, typeof b === "number", b + 1);

const readable: any = new Readable({ read() {} });
readable._maxListeners = "stream";
const c = readable.getMaxListeners();
console.log(typeof c, typeof c === "number", c + 1);

const asked: any = new EventEmitter();
asked._maxListeners = "module";
const d: any = getMaxListeners(asked);
console.log(typeof d, typeof d === "number", d + 1);

const cleared: any = new EventEmitter();
cleared._maxListeners = undefined;
const e = cleared.getMaxListeners();
console.log(typeof e, typeof e === "number", e + 1);
cleared.setMaxListeners(4);
console.log(cleared.getMaxListeners() + 1);
