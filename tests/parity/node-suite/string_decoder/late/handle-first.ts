// R-STDLIB-BIRTH: the prototype is read through an instance before the
// constructor's own `prototype` is ever read; both paths give one object.
import { StringDecoder } from "string_decoder";
const d = new StringDecoder("hex");
const p1 = Object.getPrototypeOf(d);
console.log(typeof p1.write, Object.getOwnPropertyNames(p1).length, d.write(Buffer.from("hi")));
console.log(p1 === StringDecoder.prototype, Object.getOwnPropertyDescriptor(p1, "lastChar")!.get!.name);
