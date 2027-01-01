// The label of a class names its parent from the prototype of the class, so a
// built-in parent, a function and one that was set later are named too.
import { EventEmitter } from "node:events";
import { Readable } from "node:stream";
import { inspect } from "node:util";

class Emitter extends EventEmitter {}
class Second extends Emitter {}
console.log(Emitter, Second, [Emitter], { Emitter });
console.log(class extends EventEmitter {}, class Source extends Readable {});
class M extends Map { static size = 3; }
class E extends Error {}
class B extends Uint8Array {}
class T extends EventTarget {}
console.log(M, E, B, T);
function Base() {}
class FromFunction extends Base {}
class FromNull extends null {}
console.log(FromFunction, FromNull);
class Later {}
Object.setPrototypeOf(Later, EventEmitter);
console.log(Later, inspect(Later));
class Renamed extends Base {}
Object.defineProperty(Base, "name", { value: "Other" });
console.log(Renamed);
