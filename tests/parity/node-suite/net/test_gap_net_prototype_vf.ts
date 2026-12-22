import { Server, Socket } from "node:net";
import { Session } from "node:inspector";
import { Hash, Hmac, createHash, createHmac } from "node:crypto";

// Read the exported prototypes before any instance can install methods.
console.log(typeof Server.prototype.listen, typeof Socket.prototype.connect);
console.log(typeof Session.prototype.post);
console.log(Object.getOwnPropertyNames(Hash.prototype).join(","));
console.log(Object.getOwnPropertyNames(Hmac.prototype).join(","));
console.log(typeof Hash.prototype._transform, typeof Hash.prototype._flush);
console.log(Hmac.prototype._transform === Hash.prototype._transform);
console.log(Hmac.prototype._flush === Hash.prototype._flush);

const transform = Hash.prototype._transform;
let transformCalls = 0;
Hash.prototype._transform = function (chunk, encoding, callback) {
  transformCalls++;
  return transform.call(this, chunk, encoding, callback);
};
const hash = createHash("sha256");
hash.write("abc");
hash.end();
console.log("hash", hash.read().toString("hex"));
console.log("_transform", transformCalls);
Hash.prototype._transform = transform;

const hmac = createHmac("sha256", "key");
hmac.write("abc");
hmac.end();
console.log("hmac", hmac.read().toString("hex"));

const server = new Server();
const listen2 = Server.prototype._listen2;
let listenCalls = 0;
server._listen2 = function (...args) {
  listenCalls++;
  return listen2.apply(this, args);
};
server.listen(0, "127.0.0.1", () => {
  console.log("_listen2", listenCalls);
  console.log("listening", server.listening);
  server.close(() => console.log("listening", server.listening));
});
