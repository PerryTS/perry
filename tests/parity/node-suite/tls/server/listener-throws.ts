// A throw out of a listener of a TLS server or socket is an uncaught exception.
// A `once` listener behind it waits for the next event.
import tls from "node:tls";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixture));
const cert = readFileSync(new URL("localhost-cert.pem", fixture));
const seen: string[] = [];
process.on("uncaughtException", (error: Error) => seen.push("uncaught " + error.message));

const server = tls.createServer({ key, cert }, (socket) => {
  let thrown = false;
  socket.on("data", (data) => {
    seen.push("data " + data);
    if (!thrown) { thrown = true; throw new Error("first"); }
  });
  socket.once("data", (data) => seen.push("once " + data));
  socket.on("end", () => { seen.push("end"); });
});
server.on("listening", () => { throw new Error("listening"); });
server.listen(0, "127.0.0.1");
await new Promise((resolve) => setTimeout(resolve, 30));

const client = tls.connect({ port: (server.address() as any).port, host: "127.0.0.1", rejectUnauthorized: false });
const closed = new Promise((resolve) => client.on("close", resolve));
client.resume();
for (const chunk of ["a", "b", "c"]) {
  await new Promise((resolve) => setTimeout(resolve, 60));
  client.write(chunk);
}
await new Promise((resolve) => setTimeout(resolve, 60));
client.end();
await closed;
await new Promise((resolve) => server.close(resolve));
console.log(seen.join("\n"));
