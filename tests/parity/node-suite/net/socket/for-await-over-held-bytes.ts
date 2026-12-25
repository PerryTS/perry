import type { AddressInfo } from "node:net";
import net from "node:net";

// A `for await` loop reads the bytes the socket held before the loop started.
const nap = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

const before: [string, (socket: net.Socket) => Promise<void> | void][] = [
  ["unshift", (socket) => void socket.unshift("HEAD")],
  [
    "unshift, then a wait",
    async (socket) => {
      socket.unshift("HEAD");
      await nap(20);
    },
  ],
  [
    "paused",
    async (socket) => {
      socket.pause();
      await nap(20);
    },
  ],
  ["data arrived", () => nap(100)],
];

for (const [name, prepare] of before) {
  const server = net.createServer((socket) => {
    socket.on("error", () => {});
    setTimeout(() => socket.end("tail"), 50);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const client = net.connect((server.address() as AddressInfo).port, "127.0.0.1");
  await new Promise<void>((resolve) => client.once("connect", resolve));
  const timer = setTimeout(() => client.destroy(new Error("the loop stalled")), 2000);
  let all = "";
  try {
    await prepare(client);
    for await (const chunk of client) all += chunk;
    console.log(name, "received", all);
  } catch (error: any) {
    console.log(name, "received", all, error.message);
  }
  clearTimeout(timer);
  client.destroy();
  await new Promise<void>((resolve) => server.close(() => resolve()));
}
