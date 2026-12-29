// resetAndDestroy() ends a TCP connection with RST: the other side gets
// ECONNRESET, not an end. What it does in the other states of a socket.
import https from "node:https";
import net from "node:net";
import tls from "node:tls";
import { readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
const events = (socket: net.Socket) => {
  const seen: string[] = [];
  let bytes = 0;
  socket.on("connect", () => seen.push("connect"));
  socket.on("error", (e: any) => seen.push(`error ${e.code} ${e.syscall} ${e.message}`));
  socket.on("data", (chunk) => (bytes += chunk.length));
  socket.on("end", () => seen.push("end"));
  socket.on("close", (hadError) => seen.push(`close ${hadError} ${bytes}`));
  return seen;
};
const connected = async () => {
  const server = net.createServer();
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const accepted = new Promise<net.Socket>((resolve) => server.on("connection", resolve));
  const client = net.connect((server.address() as any).port, "127.0.0.1");
  await new Promise<void>((resolve) => client.on("connect", resolve));
  const peer = await accepted;
  server.close();
  return { client, peer };
};
const run = async (label: string, act: (client: net.Socket, peer: net.Socket) => net.Socket) => {
  const { client, peer } = await connected();
  const [ofClient, ofPeer] = [events(client), events(peer)];
  const acted = act(client, peer);
  console.log(label, acted.destroyed);
  await wait(50);
  console.log("  client:", ofClient.join(", "));
  console.log("  server:", ofPeer.join(", "));
  client.destroy();
  peer.destroy();
};

await run("the server side", (_, peer) => peer.resetAndDestroy());
await run("the client side", (client) => client.resetAndDestroy());
await run("untyped", (_, peer: any) => peer.resetAndDestroy());
await run("after a write", (_, peer) => {
  peer.write("abc");
  return peer.resetAndDestroy();
});
await run("twice", (_, peer) => peer.resetAndDestroy().resetAndDestroy());
await run("after destroy()", (_, peer) => peer.destroy().resetAndDestroy());
await run("destroy() alone", (_, peer) => peer.destroy());

{
  const server = net.createServer();
  const accepted = new Promise<string[]>((resolve) =>
    server.on("connection", (peer) => resolve(events(peer))));
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const client = net.connect((server.address() as any).port, "127.0.0.1");
  const ofClient = events(client);
  console.log("while connecting", client.resetAndDestroy() === client, client.destroyed);
  const ofPeer = await accepted;
  await wait(50);
  console.log("  client:", ofClient.join(", "));
  console.log("  server:", ofPeer.join(", "));
  server.close();
}
{
  // Bytes the system did not take do not delay the close.
  const { client, peer } = await connected();
  const seen: string[] = [];
  client.on("error", (e: any) => seen.push(e.code));
  client.on("close", (hadError) => seen.push(`close ${hadError}`));
  peer.on("error", () => {});
  client.write(Buffer.alloc(30_000_000));
  await wait(20);
  console.log("a peer that does not read", client.writableLength > 0, client.resetAndDestroy().destroyed);
  await wait(50);
  console.log("  client:", seen.join(", "));
  peer.destroy();
}
const refused = (label: string, socket: net.Socket) => {
  try {
    socket.resetAndDestroy();
    console.log(label, "reset");
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
  socket.destroy();
};
{
  const read = (name: string) =>
    readFileSync(new URL(`../../tls/fixtures/${name}.pem`, import.meta.url));
  const server = tls.createServer({ key: read("localhost-key"), cert: read("localhost-cert") });
  server.on("tlsClientError", () => {});
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));
  const { port } = server.address() as any;
  const early = tls.connect({ host: "127.0.0.1", port, rejectUnauthorized: false });
  early.on("error", () => {});
  refused("a connecting TLS socket", early);
  // Only the TLS socket around a TCP socket is refused.
  const raw = net.connect(port, "127.0.0.1");
  raw.on("error", () => {});
  const around = tls.connect({ socket: raw, rejectUnauthorized: false });
  around.on("error", () => {});
  refused("a connecting TLS socket around a TCP socket", around);
  const inner = net.connect(port, "127.0.0.1");
  inner.on("error", () => {});
  const outer = tls.connect({ socket: inner, rejectUnauthorized: false });
  outer.on("error", () => {});
  refused("the TCP socket inside a connecting TLS socket", inner);
  outer.destroy();
  const client = tls.connect({ host: "127.0.0.1", port, rejectUnauthorized: false });
  client.on("error", () => {});
  await new Promise<void>((resolve) => client.on("secureConnect", resolve));
  refused("a TLS socket", client);
  server.close();
}
{
  const read = (name: string) =>
    readFileSync(new URL(`../../tls/fixtures/${name}.pem`, import.meta.url));
  const server = https.createServer({ key: read("localhost-key"), cert: read("localhost-cert") });
  server.on("tlsClientError", () => {});
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));
  const { port } = server.address() as any;
  const request = https.get({ host: "127.0.0.1", port, rejectUnauthorized: false, agent: false });
  request.on("error", () => {});
  const socket = await new Promise<net.Socket>((resolve) => request.on("socket", resolve));
  refused("the connecting socket of an https request", socket);
  server.close();
}
if (process.platform !== "win32") {
  const path = join(tmpdir(), `reset-${process.pid}.sock`);
  const server = net.createServer((peer) => peer.on("error", () => {}));
  await new Promise<void>((resolve) => server.listen(path, resolve));
  const early = net.connect(path);
  early.on("error", () => {});
  refused("a connecting pipe", early);
  const client = net.connect(path);
  client.on("error", () => {});
  await new Promise<void>((resolve) => client.on("connect", resolve));
  refused("a pipe", client);
  server.close();
}
process.exit(0);
