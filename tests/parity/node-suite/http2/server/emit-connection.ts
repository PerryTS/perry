// `server.emit('connection', socket)` hands a socket that the program accepted
// to an HTTP/2 server, which never listens itself.
import * as http2 from "node:http2";
import * as net from "node:net";

const server = http2.createServer();
server.on("connection", (socket) => console.log("connection listener", socket instanceof net.Socket));
server.on("sessionError", (error: any) => console.log("sessionError", error.code));
server.on("stream", (stream, headers) => {
  let received = 0;
  stream.on("data", (chunk) => (received += chunk.length));
  stream.on("end", () => {
    stream.respond({ ":status": 200, "x-path": String(headers[":path"]) });
    stream.end("got " + received + " bytes");
  });
});

function ask(port: number, paths: string[], size: number): Promise<void> {
  return new Promise((resolve) => {
    const client = http2.connect("http://127.0.0.1:" + port);
    client.on("error", (error: any) => console.log("client error", error.code));
    client.on("close", () => {
      console.log("client closed");
      resolve();
    });
    const answers: string[] = [];
    let open = paths.length;
    paths.forEach((path, i) => {
      const request = client.request({ ":path": path, ":method": "POST" });
      let status = "";
      let body = "";
      request.setEncoding("utf8");
      request.on("response", (headers) => (status = headers[":status"] + " " + headers["x-path"]));
      request.on("data", (chunk) => (body += chunk));
      request.on("close", () => {
        answers[i] = status + " " + body;
        if (--open === 0) {
          console.log(answers.join("\n"));
          client.close();
        }
      });
      request.end(Buffer.alloc(size));
    });
  });
}

async function serve(
  name: string,
  accept: (socket: net.Socket) => void,
  use: (port: number) => Promise<void>,
): Promise<void> {
  console.log("--", name);
  const listener = net.createServer(accept);
  await new Promise<void>((resolve) => listener.listen(0, "127.0.0.1", resolve));
  await use((listener.address() as net.AddressInfo).port);
  listener.close();
}

const hand = (socket: net.Socket) => console.log("emit", server.emit("connection", socket));

await serve("at once", hand, (port) => ask(port, ["/a", "/b"], 200_000));

// What the program read to tell the protocol goes back into the socket.
await serve(
  "after a look at the first bytes",
  (socket) => {
    socket.once("data", (first) => {
      console.log("first", JSON.stringify(first.toString("latin1", 0, 16)));
      socket.pause();
      socket.unshift(first);
      hand(socket);
    });
  },
  (port) => ask(port, ["/c"], 10),
);

// The first bytes wait in the socket until then.
await serve("later", (socket) => setTimeout(hand, 50, socket), (port) => ask(port, ["/d"], 100_000));

// A listener that throws: the caller sees it, and the socket is served.
const loud = function (this: unknown, ...args: unknown[]) {
  console.log("arguments", args.length, args[1], this === server);
  throw new Error("mine");
};
server.on("connection", loud);
await serve(
  "a listener throws",
  (socket) => {
    socket.once("data", (first) => {
      socket.pause();
      socket.unshift(first);
      try {
        server.emit("connection", socket, "two");
      } catch (error: any) {
        console.log("caught", error.message);
      }
    });
  },
  (port) => ask(port, ["/e"], 10),
);
server.off("connection", loud);

await serve(
  "twice",
  (socket) => {
    hand(socket);
    try {
      hand(socket);
    } catch (error: any) {
      console.log("caught", error.code, error.message);
    }
  },
  (port) => ask(port, ["/f"], 10),
);

await serve(
  "destroyed",
  (socket) => {
    socket.destroy();
    hand(socket);
  },
  (port) =>
    new Promise((resolve) => {
      const client = net.connect(port, "127.0.0.1");
      client.on("error", () => {});
      client.on("close", () => {
        console.log("closed");
        resolve();
      });
      client.resume();
    }),
);

const quiet = http2.createServer();
await serve(
  "destroyed, and nobody listens",
  (socket) => {
    socket.destroy();
    console.log("emit", quiet.emit("connection", socket));
  },
  (port) =>
    new Promise((resolve) => {
      const client = net.connect(port, "127.0.0.1");
      client.on("error", () => {});
      client.on("close", () => resolve());
      client.resume();
    }),
);
