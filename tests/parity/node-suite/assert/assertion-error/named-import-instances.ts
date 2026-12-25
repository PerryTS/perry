// A binding that holds an instance of a named native class reads its
// properties from the object, also without a type annotation (#17822).
import { AssertionError } from "node:assert";
import { Socket } from "node:dgram";
import { ReadStream } from "node:fs";
import { Server } from "node:http";
import { Server as SecureServer } from "node:tls";
import { Script } from "node:vm";
import { Gzip } from "node:zlib";

const server = new Server();
console.log(server.listening, server.address(), typeof server.listen, typeof server.close);
server.keepAliveTimeout = 7;
console.log(server.keepAliveTimeout);

let assigned;
assigned = new Server();
console.log(assigned.listening, typeof assigned.listen);

export const exported = new Server();
console.log(exported.listening, typeof exported.listen);

const secure = new SecureServer();
console.log(secure.listening, typeof secure.listen);

const script = new Script("2 + 3");
console.log(typeof script.runInThisContext, script.runInThisContext());

const error = new AssertionError({ message: "m", actual: 1, expected: 2, operator: "o" });
console.log(error.message, error.code, error.actual, error.expected, error.operator);

const socket = new Socket("udp4");
console.log(typeof socket.bind);
socket.close();

const gzip = new Gzip();
const packed: Buffer[] = [];
gzip.on("data", (chunk) => packed.push(chunk));
gzip.on("end", () => {
  console.log("gzip", gzip.bytesWritten, Buffer.concat(packed).subarray(0, 2).toString("hex"));

  let bytes = 0;
  const file = new ReadStream(import.meta.filename);
  file.on("data", (chunk) => {
    bytes += chunk.length;
  });
  file.on("end", () => console.log("file", bytes > 1000, file.bytesRead === bytes));
});
console.log(gzip.writable, typeof gzip.write);
gzip.end("abc");
