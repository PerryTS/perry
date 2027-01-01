// StringDecoder can be extended, and a String object names an encoding.
import { StringDecoder } from "node:string_decoder";
import * as util from "node:util";
const run = (name: string, f: () => any) => {
  try { console.log(name, f()); } catch (e: any) { console.log(name, `${e.name}: ${e.code}`); }
};
class Decoder extends StringDecoder {
  calls = 0;
  write(chunk: any) { this.calls++; return super.write(chunk).toUpperCase(); }
}
const d = new Decoder("utf8");
run("write", () => d.write(Buffer.from("a")));
run("held bytes", () => d.write(Buffer.from([0xe2, 0x82])) + "|" + (d as any).lastNeed + "|" + d.write(Buffer.from([0xac])));
run("end", () => d.end(Buffer.from([0xe2])).length);
run("own", () => [d.calls, (d as any).encoding, d instanceof Decoder, d instanceof StringDecoder].join());
run("keys", () => Object.keys(d).join());
class Plain extends StringDecoder {}
run("implicit constructor", () => new Plain("hex").write(Buffer.from("a")));
run("default encoding", () => (new Plain() as any).encoding);
run("unknown encoding", () => new Plain("nope" as any));

function Old(this: any, encoding: string) { (StringDecoder as any).call(this, encoding); }
util.inherits(Old as any, StringDecoder);
run("call", () => new (Old as any)("hex").write(Buffer.from("ab")));
run("call and instanceof", () => new (Old as any)("hex") instanceof StringDecoder);

run("String object", () => (new StringDecoder(new String("HEX") as any) as any).encoding);
run("empty string", () => (new StringDecoder("" as any) as any).encoding);
run("empty String object", () => new StringDecoder(new String("") as any));
run("array", () => new StringDecoder(["hex"] as any));
run("foreign receiver", () => StringDecoder.prototype.write.call({} as any, Buffer.from("a")).length);
