// A getter a program adds to StringDecoder.prototype is read before the arguments run.
import { StringDecoder } from "node:string_decoder";

const log: string[] = [];
const decoder: any = new StringDecoder("utf8");
Object.defineProperty(StringDecoder.prototype, "added", {
  configurable: true,
  get() {
    log.push("get");
    return (x: number) => {
      log.push("call");
      return x + 1;
    };
  },
});
console.log(decoder.added((log.push("argument"), 1)), log.join());
console.log(decoder.write(Buffer.from("text")));
