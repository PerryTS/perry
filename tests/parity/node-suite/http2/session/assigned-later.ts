// The methods of a handle run without arguments also when the variable got the
// handle after its declaration.
import * as crypto from "node:crypto";
import * as http2 from "node:http2";
import * as tls from "node:tls";
import { connect } from "node:http2";
import { once } from "node:events";

const server = http2.createServer((_request, response) => response.end("ok"));
server.listen(0);
await once(server, "listening");
const authority = `http://localhost:${(server.address() as any).port}`;

for (const [name, open] of [["member", 0], ["import", 1], ["member", 0]] as const) {
  let session: any;
  if (open) session = connect(authority); else session = http2.connect(authority);
  const request = session.request({ ":path": "/" });
  request.resume();
  request.on("close", () => { console.log(name, "request closed"); session.close(); });
  await once(session, "close");
  console.log(name, "session closed", session.closed, session.destroyed);
}

let destroyed: any;
destroyed = http2.connect(authority);
destroyed.on("connect", () => destroyed.destroy());
await once(destroyed, "close");
console.log("destroyed", destroyed.destroyed);

let plain: any;
plain = http2.createServer();
plain.listen(0);
await once(plain, "listening");
console.log("address", typeof plain.address().port);
plain.close();
await once(plain, "close");

let secure: any;
secure = tls.createServer({});
secure.listen(0);
await once(secure, "listening");
console.log("address", typeof secure.address().port);
secure.close();
await once(secure, "close");

let ecdh: any;
ecdh = crypto.createECDH("prime256v1");
console.log("keys", ecdh.generateKeys().length, ecdh.getPrivateKey().length > 0);

let holder: any;
const start = () => { holder = http2.connect(authority); };
start();
holder.on("connect", () => holder.close());
await once(holder, "close");
console.log("assigned in a function", holder.closed);
server.close();
await once(server, "close");
console.log("server closed");
