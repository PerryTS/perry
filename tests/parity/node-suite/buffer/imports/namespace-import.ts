import * as buffer from "node:buffer";
import { Buffer } from "node:buffer";

const b = Buffer.from("ns");
console.log("namespace object:", typeof buffer);
console.log("namespace fallback from:", b.toString("utf8"));
console.log("namespace keys type:", typeof Object.keys(buffer).join(","));
console.log("namespace atob:", buffer.atob("aGVsbG8="));
console.log("namespace btoa:", buffer.btoa("hello"));
const ns: any = buffer;
const { atob, btoa } = ns;
console.log("detached atob/btoa:", atob("aGk="), btoa("hi"));
console.log("namespace transcode:", buffer.transcode(Buffer.from("hi"), "utf8", "utf16le").toString("hex"));
const fails = (label: string, f: () => unknown) => {
  try { console.log(label, f()); } catch (e: any) { console.log(label, e.name, e.code, e.message); }
};
fails("atob():", () => ns.atob());
fails("btoa():", () => ns.btoa());
fails("btoa(undefined):", () => buffer.btoa(undefined as any));
fails("atob(Symbol):", () => buffer.atob(Symbol("s") as any));
fails("btoa(Symbol):", () => buffer.btoa(Symbol("s") as any));
console.log("transcode utf8 invalid:", buffer.transcode(Buffer.from([0x61, 0xff]), "utf8", "utf8").toString("hex"));
console.log("transcode ascii high:", buffer.transcode(Buffer.from([0xff]), "ascii", "utf8").toString("hex"));
