// A client that sends its next request while the server is still answering the
// one before has to wait once the connection's buffers are full. Every request
// is answered, in the order it was sent.
import http from "node:http";
import net from "node:net";

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
let open: () => void = () => {};
let gate = Promise.resolve();
const server = http.createServer({ requestTimeout: 0 }, async (request, response) => {
  await gate;
  let length = 0;
  try {
    for await (const chunk of request) length += (chunk as Buffer).length;
  } catch {
    return; // the client is gone
  }
  response.end(`${request.url} ${length}`);
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const post = (path: string, length: number, headers = "") =>
  `POST ${path} HTTP/1.1\r\nHost: a\r\nContent-Length: ${length}\r\n${headers}\r\n`;

const connect = () => {
  const socket = net.connect((server.address() as any).port, "127.0.0.1");
  let text = "";
  const waiting: (() => void)[] = [];
  socket.on("data", (chunk) => {
    text += chunk;
    for (const check of waiting.splice(0)) check();
  });
  // The bodies of the responses so far, once there are `count` of them.
  const answers = async (count: number) => {
    for (;;) {
      const found = [...text.matchAll(/\/[a-z]*\d* \d+(?=HTTP|\r|$)/g)].map((match) => match[0]);
      if (found.length >= count) return found;
      await new Promise<void>((resolve) => waiting.push(resolve));
    }
  };
  return { socket, answers, seen: () => text };
};
const hold = () => {
  gate = new Promise<void>((resolve) => (open = resolve));
};

{
  hold();
  const { socket, answers } = connect();
  const size = 48 * 1024 * 1024;
  socket.write(post("/first", 1) + "x" + post("/second", size));
  socket.write(Buffer.alloc(size, 120));
  await wait(400);
  console.log("the client waits", socket.writableLength > 0);
  open();
  console.log(await answers(2));
  console.log("all was taken", socket.writableLength === 0);
  socket.write(post("/third", 0));
  console.log((await answers(3))[2]);
  socket.destroy();
}
{
  hold();
  const { socket, answers } = connect();
  const count = 3000;
  let batch = post("/first", 1) + "x";
  for (let i = 0; i < count; i++) batch += post(`/n${i}`, i % 7) + "y".repeat(i % 7);
  socket.write(batch);
  await wait(50);
  open();
  const found = await answers(count + 1);
  console.log("in order", found.every((text, i) => text === (i ? `/n${i - 1} ${(i - 1) % 7}` : "/first 1")));
  socket.destroy();
}
{
  hold();
  const { socket, answers, seen } = connect();
  socket.write(post("/first", 1) + "x" + post("/expects", 5, "Expect: 100-continue\r\n"));
  await wait(50);
  open();
  while (!seen().includes("100 Continue")) await wait(5);
  socket.write("hello");
  console.log(await answers(2));
  socket.destroy();
}
{
  // The client gives up while it waits: the server goes on.
  hold();
  const { socket } = connect();
  socket.on("error", () => {});
  socket.write(post("/first", 1) + "x" + post("/second", 1 << 26));
  socket.write(Buffer.alloc(1 << 24));
  await wait(100);
  socket.destroy();
  open();
  const next = connect();
  next.socket.write(post("/after", 2) + "ab");
  console.log(await next.answers(1));
  next.socket.destroy();
}
server.close();
process.exit(0);
