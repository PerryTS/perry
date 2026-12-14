// process.stdout / process.stderr do not own `write`: it is inherited from the
// stream's prototype chain, so a `write` stored on that prototype is what
// console.* and a direct `process.stdout.write(...)` call. The parity runner
// merges stdout and stderr, so each patch captures what it receives and the
// results print after the original is restored.
import { Writable } from "node:stream";

const has = (o: object, k: string) => Object.prototype.hasOwnProperty.call(o, k);
console.log("stdout own write:", has(process.stdout, "write"));
console.log("stderr own write:", has(process.stderr, "write"));
console.log("stdout instanceof Writable:", process.stdout instanceof Writable);
console.log("stderr instanceof Writable:", process.stderr instanceof Writable);

function patchProto(stream: object, fn: (...a: any[]) => any): () => void {
  const proto = Object.getPrototypeOf(stream);
  const saved = Object.getOwnPropertyDescriptor(proto, "write");
  Object.defineProperty(proto, "write", {
    configurable: true,
    writable: true,
    enumerable: false,
    value: fn,
  });
  return () => {
    if (saved) Object.defineProperty(proto, "write", saved);
    else delete proto.write;
  };
}

const outSeen: string[] = [];
let outThis = true;
const restoreOut = patchProto(process.stdout, function (this: unknown, chunk: unknown) {
  if (this !== process.stdout) outThis = false;
  outSeen.push(String(chunk));
  return true;
});
console.log("via console.log");
process.stdout.write("direct write");
restoreOut();

const errSeen: string[] = [];
let errThis = true;
const restoreErr = patchProto(process.stderr, function (this: unknown, chunk: unknown) {
  if (this !== process.stderr) errThis = false;
  errSeen.push(String(chunk));
  return true;
});
console.error("via console.error");
console.warn("via console.warn");
restoreErr();

console.log("stdout captured:", JSON.stringify(outSeen), outThis);
console.log("stderr captured:", JSON.stringify(errSeen), errThis);
console.log("stdout own write after restore:", has(process.stdout, "write"));
process.stdout.write("restored\n");
