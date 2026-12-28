// A TLS socket and the socket below it have a default encoding each.
import { readFileSync } from "node:fs";
import net from "node:net";
import tls from "node:tls";

const fixture = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixture));
const cert = readFileSync(new URL("localhost-cert.pem", fixture));
for (const which of ["below", "wrapper"]) {
  let received: (bytes: Buffer) => void;
  const done = new Promise<Buffer>((resolve) => { received = resolve; });
  const server = tls.createServer({ key, cert }, (socket) => {
    const chunks: Buffer[] = [];
    socket.on("data", (chunk) => chunks.push(chunk));
    socket.on("end", () => { received(Buffer.concat(chunks)); socket.end(); server.close(); });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const below = net.connect((server.address() as any).port, "127.0.0.1");
  await new Promise((resolve) => below.on("connect", resolve));
  const wrapper = tls.connect({ socket: below, rejectUnauthorized: false });
  (which === "below" ? below : wrapper).setDefaultEncoding("hex");
  await new Promise((resolve) => wrapper.on("secureConnect", resolve));
  wrapper.end("4142");
  console.log(which, await done);
}
