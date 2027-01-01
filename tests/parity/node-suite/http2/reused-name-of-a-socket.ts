// A variable with the name of a socket in another block is no socket: the
// address of an http2 server has a port.
import http2 from "node:http2";
import net from "node:net";
import { s } from "./fixtures/exported-server.ts";

{
  const s = new net.Socket();
  s.destroy();
}
for (const s of [http2.createServer()]) {
  await new Promise<void>((resolve) => s.listen(0, "127.0.0.1", () => resolve()));
  console.log(typeof (s.address() as net.AddressInfo).port);
  for (const t of [s]) {
    const read = () => typeof (t.address() as net.AddressInfo).port;
    console.log(read());
  }
  s.close();
}
console.log(typeof (s.address() as net.AddressInfo).port);
s.close();
