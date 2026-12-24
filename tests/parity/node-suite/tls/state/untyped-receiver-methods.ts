// The methods of TLSSocket.prototype on a socket whose type the compiler does
// not know, called by name, by a computed key and through the prototype.
import { readFileSync } from "node:fs";
import * as net from "node:net";
import * as tls from "node:tls";

const fixture = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixture));
const cert = readFileSync(new URL("localhost-cert.pem", fixture));
const names = ["getX509Certificate", "getPeerX509Certificate", "getSharedSigalgs", "setKeyCert"];

const byName: Record<string, (socket: any) => unknown> = {
  getX509Certificate: (socket) => socket.getX509Certificate(),
  getPeerX509Certificate: (socket) => socket.getPeerX509Certificate(),
  getSharedSigalgs: (socket) => socket.getSharedSigalgs(),
  setKeyCert: (socket) => socket.setKeyCert(),
};
const show = (value: any) => {
  if (Array.isArray(value)) return value.length === 0 ? "empty list" : "list";
  return value?.subject ?? String(value);
};
const all = (label: string, socket: any) => {
  for (const name of names) {
    const method = (tls.TLSSocket.prototype as any)[name];
    const values = [byName[name](socket), socket[name](), method.call(socket), method.apply(socket, [])];
    console.log(label, name, values.map(show).join(" | "));
  }
};

const idle = tls.connect({ socket: new net.Socket() });
idle.on("error", () => {});
all("before the handshake:", idle);
idle.destroy();

for (const name of names) {
  const method = (tls.TLSSocket.prototype as any)[name];
  const others = [{}, Object.create(tls.TLSSocket.prototype), new net.Socket()];
  console.log("no TLS socket:", name, others.map((other) => String(method.call(other))).join(" | "));
}

const server = tls.createServer({ key, cert }, (socket) => socket.on("error", () => {}));
server.listen(0, "127.0.0.1", () => {
  const { port } = server.address() as net.AddressInfo;
  const options = { port, host: "127.0.0.1", rejectUnauthorized: false };
  const socket: any = tls.connect(options, () => {
    all("connected:", socket);
    socket.destroy();
    server.close();
  });
});
