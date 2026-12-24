// A connection that both sides ended does not keep the program running because
// of what nobody read from it.
import * as fs from "node:fs";
import * as tls from "node:tls";
import { join } from "node:path";

const fixtures = join(import.meta.dirname, "../fixtures");
const cert = fs.readFileSync(join(fixtures, "localhost-cert.pem"));
const key = fs.readFileSync(join(fixtures, "localhost-key.pem"));
const server = tls.createServer({ key, cert }, (socket) => {
  socket.on("end", () => console.log("unexpected end"));
  socket.end("bye", () => console.log("ended"));
});
server.listen(0, "127.0.0.1", () => {
  const client = tls.connect({ port: (server.address() as any).port, host: "127.0.0.1", rejectUnauthorized: false });
  client.write("nobody reads this");
  client.on("data", (d) => console.log("client got", d.toString()));
  client.on("close", () => { console.log("client closed"); server.close(() => console.log("unexpected close")); });
});
process.on("exit", (code) => console.log("exit", code));
