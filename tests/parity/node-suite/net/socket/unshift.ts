import http from "node:http";
import net from "node:net";
import { PassThrough } from "node:stream";

// Bytes put back with unshift() reach whoever reads the socket next.
// The peer sends "H", and "T" with its end once `more` was called: one byte at a
// time, so that a chunk is the same however the connection is cut.
type Log = (...parts: any[]) => void;
type Use = (socket: net.Socket, log: Log, more: () => void) => void;

const exchange = (name: string, use: Use, options: Partial<net.SocketConstructorOpts> = {}) =>
  new Promise<void>((resolve) => {
    const server = net.createServer((socket) => {
      socket.on("error", () => {});
      socket.write("H");
      socket.once("data", () => socket.end("T"));
    });
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address() as net.AddressInfo;
      const socket = net.connect({ port, host: "127.0.0.1", ...options });
      socket.on("close", (failed) => {
        console.log(name, "close", failed);
        server.close(() => resolve());
      });
      use(
        socket,
        (...parts) => console.log(name, ...parts),
        () => void socket.write("more"),
      );
    });
  });

const collect = (socket: net.Socket, log: Log) => {
  let all = "";
  socket.on("data", (chunk) => (all += chunk));
  socket.on("end", () => log("received", all));
};

await exchange("before data", (socket, log, more) => {
  log("returns", socket.unshift("first,"));
  socket.unshift(Buffer.from("zero,"));
  log("length", socket.readableLength);
  collect(socket, log);
  more();
});

await exchange("inside data", (socket, log, more) => {
  const seen: string[] = [];
  socket.on("data", (chunk) => {
    seen.push(String(chunk));
    if (seen.length > 1) return;
    log("returns", socket.unshift("back"));
    seen.push("after");
    more();
  });
  socket.on("end", () => log(seen.join(" ")));
});

await exchange("handed over", (socket, log, more) => {
  socket.once("data", () => {
    socket.pause();
    socket.unshift("BODY");
    log("held", socket.readableLength, socket.isPaused());
    setTimeout(() => {
      collect(socket, log);
      socket.resume();
      more();
    }, 5);
  });
});

await exchange("paused, in order", (socket, log, more) => {
  socket.pause();
  socket.unshift("3");
  socket.unshift("2");
  socket.unshift(new Uint8Array([49]));
  socket.unshift("");
  collect(socket, log);
  socket.resume();
  more();
});

await exchange("readable", (socket, log, more) => {
  const onReadable = () => {
    if (socket.read() === null) return;
    socket.removeListener("readable", onReadable);
    socket.unshift("BODY");
    log("next", String(socket.read(2)));
    collect(socket, log);
    more();
  };
  socket.on("readable", onReadable);
});

await exchange("readable again", (socket, log, more) => {
  const seen: string[] = [];
  socket.on("readable", () => {
    let chunk;
    while ((chunk = socket.read()) !== null) {
      seen.push(String(chunk));
      if (seen.length === 1) {
        socket.unshift("again");
        more();
        return;
      }
    }
  });
  socket.on("end", () => log(seen.join(" ")));
});

await exchange("encodings", (socket, log, more) => {
  socket.pause();
  socket.setEncoding("utf8");
  socket.unshift("é", "latin1");
  socket.unshift("6869", "hex");
  socket.unshift("w7E=", "base64");
  collect(socket, log);
  socket.resume();
  more();
});

await exchange("bytes under an encoding", (socket, log, more) => {
  socket.setEncoding("utf8");
  const seen: string[] = [];
  socket.on("data", (chunk) => {
    seen.push(typeof chunk === "string" ? chunk : `bytes ${chunk.toString("hex")}`);
    if (seen.length > 1) return;
    socket.unshift(Buffer.from([0xff]));
    socket.unshift("é", "latin1");
    more();
  });
  socket.on("end", () => log(seen.join(" ")));
});

await exchange("for await", async (socket, log, more) => {
  socket.unshift("start,");
  more();
  let all = "";
  for await (const chunk of socket) all += chunk;
  log("received", all);
});

await exchange("pipe", (socket, log, more) => {
  const through = new PassThrough();
  socket.unshift("start,");
  socket.pipe(through);
  more();
  let all = "";
  through.on("data", (chunk) => (all += chunk));
  through.on("end", () => log("received", all));
});

await exchange("after end", (socket, log, more) => {
  socket.resume();
  more();
  socket.on("error", (error: any) => log(error.name, error.code, error.message));
  socket.on("end", () => log("returns", socket.unshift(""), socket.unshift("late")));
});

await exchange("not a chunk", (socket, log) => {
  socket.on("error", (error: any) => log(error.name, error.code, error.message));
  log("returns", socket.unshift(5 as any));
});

await exchange("nothing", (socket, log, more) => {
  log("returns", socket.unshift(undefined as any));
  try {
    socket.unshift("x", "nope" as any);
  } catch (error: any) {
    log(error.name, error.code);
  }
  collect(socket, log);
  more();
});

// null ends the readable side before the peer does.
const ends = (socket: net.Socket, log: Log) => {
  for (const event of ["end", "finish"]) socket.on(event, () => log(event, socket.readableEnded));
};

await exchange("null, flowing", (socket, log) => {
  ends(socket, log);
  socket.on("data", (chunk) => {
    log("data", String(chunk));
    log("returns", socket.unshift(null), socket.unshift(null), socket.readableEnded);
  });
});

await exchange("null, with bytes held", (socket, log) => {
  ends(socket, log);
  socket.once("data", () => {
    socket.pause();
    socket.unshift("held");
    log("returns", socket.unshift(null), socket.readableLength);
    socket.on("data", (chunk) => log("data", String(chunk)));
    setTimeout(() => {
      log("resume");
      socket.resume();
    }, 20);
  });
});

await exchange("null, then bytes", (socket, log) => {
  ends(socket, log);
  socket.once("data", () => {
    socket.pause();
    log("returns", socket.unshift(null), socket.unshift("late"), socket.readableLength);
    socket.on("data", (chunk) => log("data", String(chunk)));
    socket.resume();
  });
});

await exchange("null, readable", (socket, log) => {
  ends(socket, log);
  socket.on("readable", () => {
    const chunk = socket.read();
    log("readable", String(chunk));
    if (chunk !== null) log("returns", socket.unshift(null));
  });
});

await exchange("null, paused", (socket, log) => {
  ends(socket, log);
  socket.once("data", () => {
    socket.pause();
    log("returns", socket.unshift(null));
    setTimeout(() => {
      log("resume");
      socket.resume();
    }, 20);
  });
});

await exchange(
  "null, then the peer writes",
  (socket, log, more) => {
    ends(socket, log);
    socket.on("error", (error: any) => log(error.name, error.code, error.message));
    socket.once("data", () => setTimeout(() => socket.unshift(null), 5));
    socket.on("end", more);
  },
  { allowHalfOpen: true },
);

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
