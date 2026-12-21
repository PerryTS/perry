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
