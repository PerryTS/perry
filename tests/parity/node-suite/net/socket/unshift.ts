import http from "node:http";
import net from "node:net";
import { PassThrough } from "node:stream";

// Bytes put back with unshift() reach whoever reads the socket next.
type Use = (socket: net.Socket, log: (...parts: any[]) => void) => void;

const exchange = (name: string, use: Use, chunks: string[] = ["HEAD|BODY", "|TAIL"]) =>
  new Promise<void>((resolve) => {
    const server = net.createServer((socket) => {
      socket.on("error", () => {});
      socket.write(chunks[0]);
      setTimeout(() => socket.end(chunks[1]), 100);
      socket.resume();
    });
    server.listen(0, "127.0.0.1", () => {
      const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
      socket.on("close", (failed) => {
        console.log(name, "close", failed);
        server.close(() => resolve());
      });
      use(socket, (...parts) => console.log(name, ...parts));
    });
  });

const collect = (socket: net.Socket, log: (...parts: any[]) => void) => {
  let all = "";
  socket.on("data", (chunk) => (all += chunk));
  socket.on("end", () => log("received", all));
};

await exchange("before data", (socket, log) => {
  log("returns", socket.unshift("first,"));
  socket.unshift(Buffer.from("zero,"));
  log("length", socket.readableLength);
  collect(socket, log);
});

await exchange("inside data", (socket, log) => {
  const seen: string[] = [];
  let once = false;
  socket.on("data", (chunk) => {
    seen.push(String(chunk));
    if (!once) {
      once = true;
      log("returns", socket.unshift(chunk.subarray(5)));
      seen.push("after");
    }
  });
  socket.on("end", () => log(seen.join(" ")));
});

await exchange("handed over", (socket, log) => {
  socket.once("data", (chunk) => {
    socket.pause();
    socket.unshift(chunk.subarray(5));
    log("held", socket.readableLength, socket.isPaused());
    setTimeout(() => {
      collect(socket, log);
      socket.resume();
    }, 5);
  });
});

await exchange("paused, in order", (socket, log) => {
  socket.pause();
  socket.unshift("3");
  socket.unshift("2");
  socket.unshift(new Uint8Array([49]));
  socket.unshift("");
  collect(socket, log);
  socket.resume();
});

await exchange("readable", (socket, log) => {
  let header = "";
  const onReadable = () => {
    let chunk;
    while ((chunk = socket.read()) !== null) {
      header += chunk;
      const at = header.indexOf("|");
      if (at < 0) continue;
      const rest = Buffer.from(header.slice(at + 1));
      socket.removeListener("readable", onReadable);
      if (rest.length) socket.unshift(rest);
      log("header", header.slice(0, at), "next", String(socket.read(2)));
      collect(socket, log);
      return;
    }
  };
  socket.on("readable", onReadable);
});

await exchange("readable again", (socket, log) => {
  const seen: string[] = [];
  let once = false;
  socket.on("readable", () => {
    let chunk;
    while ((chunk = socket.read()) !== null) {
      seen.push(String(chunk));
      if (!once) {
        once = true;
        socket.unshift("again");
        return;
      }
    }
  });
  socket.on("end", () => log(seen.join(" ")));
});

await exchange("encodings", (socket, log) => {
  socket.pause();
  socket.setEncoding("utf8");
  socket.unshift("é", "latin1");
  socket.unshift("6869", "hex");
  socket.unshift("w7E=", "base64");
  collect(socket, log);
  socket.resume();
});

await exchange("bytes under an encoding", (socket, log) => {
  socket.setEncoding("utf8");
  const seen: string[] = [];
  let once = false;
  socket.on("data", (chunk) => {
    seen.push(typeof chunk === "string" ? chunk : `bytes ${chunk.toString("hex")}`);
    if (once) return;
    once = true;
    socket.unshift(Buffer.from([0xff]));
    socket.unshift("é", "latin1");
  });
  socket.on("end", () => log(seen.join(" ")));
});

await exchange("for await", async (socket, log) => {
  socket.unshift("start,");
  let all = "";
  for await (const chunk of socket) all += chunk;
  log("received", all);
});

await exchange("pipe", (socket, log) => {
  const through = new PassThrough();
  socket.unshift("start,");
  socket.pipe(through);
  let all = "";
  through.on("data", (chunk) => (all += chunk));
  through.on("end", () => log("received", all));
});

await exchange("after end", (socket, log) => {
  socket.resume();
  socket.on("error", (error: any) => log(error.name, error.code, error.message));
  socket.on("end", () => log("returns", socket.unshift(""), socket.unshift("late")));
});

await exchange("not a chunk", (socket, log) => {
  socket.on("error", (error: any) => log(error.name, error.code, error.message));
  log("returns", socket.unshift(5 as any));
});

await exchange("nothing", (socket, log) => {
  log("returns", socket.unshift(undefined as any));
  try {
    socket.unshift("x", "nope" as any);
  } catch (error: any) {
    log(error.name, error.code);
  }
  collect(socket, log);
});

// The head of an 'upgrade' and of a 'connect', on both sides.
for (const kind of ["upgrade", "connect"] as const) {
  const server = http.createServer();
  server.on(kind, (request, socket: net.Socket, head: Buffer) => {
    socket.write("HTTP/1.1 101 Switching\r\nConnection: upgrade\r\nUpgrade: raw\r\n\r\nserver head,");
    if (head.length) socket.unshift(head);
    let all = "";
    socket.on("data", (chunk) => (all += chunk));
    socket.on("end", () => {
      console.log(kind, "server received", all);
      socket.end("server tail");
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as net.AddressInfo;
  const lines =
    kind === "upgrade"
      ? "GET / HTTP/1.1\r\nHost: x\r\nConnection: upgrade\r\nUpgrade: raw\r\n\r\n"
      : "CONNECT x:1 HTTP/1.1\r\nHost: x:1\r\n\r\n";
  const raw = net.connect(port, "127.0.0.1", () => raw.write(`${lines}client head,`));
  await new Promise<void>((resolve) => {
    let all = "";
    raw.once("data", () => raw.end("client tail"));
    raw.on("data", (chunk) => (all += chunk));
    raw.on("close", () => {
      console.log(kind, "client received", all.split("\r\n\r\n")[1]);
      resolve();
    });
  });
  const request = http.request({
    port,
    host: "127.0.0.1",
    ...(kind === "upgrade"
      ? { headers: { connection: "upgrade", upgrade: "raw" } }
      : { method: "CONNECT", path: "x:1" }),
  });
  request.end();
  await new Promise<void>((resolve) => {
    request.on(kind, (response, socket: net.Socket, head: Buffer) => {
      socket.unshift(head);
      socket.unshift("put back,");
      let all = "";
      socket.on("data", (chunk) => (all += chunk));
      socket.on("close", () => {
        console.log(kind, "request received", all);
        resolve();
      });
      socket.end("client tail");
    });
  });
  await new Promise<void>((resolve) => server.close(() => resolve()));
}
