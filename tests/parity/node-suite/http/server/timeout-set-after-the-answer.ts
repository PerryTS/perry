// A connection has one timer: a timeout the program sets once a request is
// answered takes the place of the keep-alive limit, and zero turns it off. One
// set before `'finish'` is replaced by the limit.
import http from "node:http";
import net from "node:net";
import { Readable } from "node:stream";

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const LIMIT = 1000;

async function connect(handler: http.RequestListener, head: string) {
  const server = http.createServer({ keepAliveTimeout: LIMIT }, (req, res) => {
    req.on("error", () => {});
    handler(req, res);
  });
  (server as any).keepAliveTimeoutBuffer = 0;
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const start = Date.now();
  const client = { socket: net.connect((server.address() as net.AddressInfo).port, "127.0.0.1"), answer: "", closed: 0, server };
  client.socket.on("data", (chunk) => (client.answer += chunk.toString("latin1")));
  client.socket.on("error", () => {});
  client.socket.on("close", () => (client.closed = Date.now() - start));
  client.socket.write(head);
  return client;
}
type Client = Awaited<ReturnType<typeof connect>>;
const end = (client: Client) => {
  const closed = client.closed === 0 ? "open" : client.closed < LIMIT * 0.8 ? "before the limit" : "at the limit";
  client.socket.destroy();
  client.server.close();
  client.server.closeAllConnections();
  return closed;
};
const heads: Record<string, string> = {
  upload: "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 9\r\n\r\nabc",
  request: "GET / HTTP/1.1\r\nHost: x\r\n\r\n",
};

const moments: Record<string, (res: http.ServerResponse, set: () => void) => void> = {
  "before end": (res, set) => { set(); res.end("a"); },
  "after end": (res, set) => { res.end("a"); set(); },
  "end callback": (res, set) => { res.end("a", set); },
  "finish": (res, set) => { res.on("finish", set); res.end("a"); },
  "later": (res, set) => { res.end("a"); setTimeout(set, 50); },
};
const rows: Promise<string>[] = [];
for (const kind of Object.keys(heads)) {
  for (const [moment, place] of Object.entries(moments)) {
    for (const ms of [200, 0]) {
      rows.push((async () => {
        let heard = 0;
        const client = await connect((req, res) => place(res, () => {
          if (ms > 0) req.socket.setTimeout(ms, () => heard++);
          else req.socket.setTimeout(0);
        }), heads[kind]);
        await wait(LIMIT * 2);
        return `${kind}, ${moment}, ${ms}: heard ${heard}, ${end(client)}`;
      })());
    }
  }
}
for (const row of await Promise.all(rows)) console.log(row);

// The timeout of an answered request keeps the connection when it is heard.
{
  let heard = 0;
  const client = await connect((req, res) => {
    res.end("a");
    setTimeout(() => req.setTimeout(200, () => heard++), 50);
  }, heads.upload);
  await wait(LIMIT * 2);
  console.log("request", heard, end(client));
}
// A request whose web stream was cancelled has lost its socket: the limit replaces the timeout all the same.
{
  const client = await connect(async (req, res) => {
    const { socket } = req;
    await Readable.toWeb(req).cancel(new Error("enough"));
    res.end("a");
    socket.setTimeout(0);
  }, heads.upload);
  await wait(LIMIT * 2);
  console.log("cancelled", end(client));
}
// The next request has the timeout of the server again, which is none.
for (const together of [true, false]) {
  const client = await connect((req, res) => {
    if (req.method === "GET") return void setTimeout(() => res.end("b"), 800);
    res.end("a");
    setTimeout(() => req.socket.setTimeout(400), 20);
  }, heads.upload);
  await wait(200);
  client.socket.write("x".repeat(6) + (together ? heads.request : ""));
  await wait(50);
  if (!together) client.socket.write(heads.request);
  await wait(1200);
  console.log("next request", together, client.answer.split("HTTP/1.1 200").length - 1, "answers");
  end(client);
}
