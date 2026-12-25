import { readFileSync } from "node:fs";
import type { AddressInfo } from "node:net";
import tls from "node:tls";

// unshift() on both sockets of a TLS connection.
const pem = (name: string) => readFileSync(new URL(`../fixtures/${name}`, import.meta.url));
const options = { key: pem("localhost-key.pem"), cert: pem("localhost-cert.pem") };

const collect = (socket: tls.TLSSocket, log: (...parts: any[]) => void) => {
  let all = "";
  socket.on("data", (chunk) => (all += chunk));
  return new Promise<void>((resolve) =>
    socket.on("end", () => {
      log("received", all);
      resolve();
    }),
  );
};

// The peer sends "H", and `last` with its end once it hears "more": a chunk is
// the same however the connection is cut.
type Read = (socket: tls.TLSSocket, log: (...parts: any[]) => void) => Promise<unknown>;

const more = (socket: tls.TLSSocket) => void socket.write("more");
const head = (socket: tls.TLSSocket) => new Promise((resolve) => socket.once("data", resolve));
const ended = (socket: tls.TLSSocket) => new Promise((resolve) => socket.on("end", resolve));

const reads: [string, Read, string?][] = [
  [
    "handed over",
    async (socket, log) => {
      await new Promise<void>((resolve) =>
        socket.once("data", () => {
          socket.pause();
          resolve();
        }),
      );
      socket.unshift("BODY");
      log("returns", socket.unshift("é", "latin1"), socket.readableLength);
      const done = collect(socket, log);
      socket.resume();
      more(socket);
      await done;
    },
  ],
  [
    "handed over, flowing",
    async (socket, log) => {
      await new Promise<void>((resolve) =>
        socket.once("data", (chunk) => {
          log("returns", socket.unshift(chunk), socket.readableLength);
          collect(socket, log).then(resolve);
          more(socket);
        }),
      );
    },
  ],
  [
    "inside data",
    async (socket, log) => {
      let first = true;
      socket.on("data", (chunk) => {
        log(String(chunk));
        if (first) {
          first = false;
          socket.unshift(new Uint8Array([66]));
          log("after");
          more(socket);
        }
      });
      await ended(socket);
    },
  ],
  [
    "readable",
    async (socket, log) => {
      let first = true;
      const seen: string[] = [];
      socket.on("readable", () => {
        let chunk;
        while ((chunk = socket.read()) !== null) {
          seen.push(String(chunk));
          if (first) {
            first = false;
            socket.unshift("2");
            socket.unshift("1");
            seen.push(String(socket.read(1)));
            more(socket);
          }
        }
      });
      await ended(socket);
      log(seen.join(" "));
    },
  ],
  [
    // One byte per event: what is put back wakes the reader again, also when
    // the end of the connection arrives with the data.
    "readable, the rest each time",
    async (socket, log) => {
      let all = "";
      socket.on("readable", () => {
        const chunk = socket.read();
        if (chunk === null) return;
        all += String.fromCharCode(chunk[0]);
        if (chunk.length > 1) socket.unshift(chunk.subarray(1));
      });
      more(socket);
      await ended(socket);
      log(all);
    },
    "TAIL",
  ],
  [
    "after end",
    async (socket, log) => {
      socket.resume();
      more(socket);
      await new Promise<void>((resolve) => {
        socket.on("error", (error: NodeJS.ErrnoException) => {
          log(error.code, error.message);
          resolve();
        });
        socket.on("end", () => log("returns", socket.unshift("late")));
      });
    },
  ],
  [
    "null, flowing",
    async (socket, log) => {
      const end = ended(socket);
      socket.on("data", (chunk) => {
        log("data", String(chunk));
        log("returns", socket.unshift(null), socket.unshift(null), socket.readableEnded);
      });
      await end;
      log("end", socket.readableEnded);
      await new Promise((resolve) => socket.on("close", resolve));
      log("close");
    },
  ],
  [
    "null, with bytes held",
    async (socket, log) => {
      await new Promise<void>((resolve) =>
        socket.once("data", () => {
          socket.pause();
          socket.unshift("held");
          log("returns", socket.unshift(null), socket.unshift("late,"), socket.readableLength);
          resolve();
        }),
      );
      const done = collect(socket, log);
      await new Promise((resolve) => setTimeout(resolve, 20));
      log("resume");
      socket.resume();
      await done;
    },
  ],
  [
    "null, readable",
    async (socket, log) => {
      socket.on("readable", () => {
        const chunk = socket.read();
        log("readable", String(chunk));
        if (chunk !== null) log("returns", socket.unshift(null));
      });
      await ended(socket);
      log("end");
    },
  ],
  [
    "null, then the peer writes",
    async (socket, log) => {
      const failed = new Promise<void>((resolve) =>
        socket.on("error", (error: NodeJS.ErrnoException) => {
          log(error.code, error.message);
          resolve();
        }),
      );
      await head(socket);
      socket.unshift(null);
      more(socket);
      await failed;
    },
  ],
];

const send = (socket: tls.TLSSocket, last: string) => {
  socket.on("error", () => {});
  socket.write("H");
  socket.once("data", () => socket.end(last));
};

for (const [name, read, last = "T"] of reads) {
  for (const side of ["client", "server"]) {
    let readerDone = () => {};
    const reader = new Promise<void>((resolve) => (readerDone = resolve));
    await new Promise<void>((resolve) => {
      const log = (...parts: any[]) => console.log(side, name, ...parts);
      const half = { allowHalfOpen: name === "null, then the peer writes" };
      const server = tls.createServer({ ...options, ...half }, async (socket) => {
        if (side === "client") return send(socket, last);
        await read(socket, log);
        readerDone();
        socket.destroy();
      });
      server.listen(0, "127.0.0.1", () => {
        const { port } = server.address() as AddressInfo;
        const where = { port, host: "127.0.0.1", rejectUnauthorized: false, ...half };
        const client = tls.connect(where, async () => {
          if (side === "server") return send(client, last);
          await read(client, log);
          readerDone();
          client.destroy();
        });
        client.on("close", () => server.close(() => resolve()));
      });
    });
    await reader;
  }
}
