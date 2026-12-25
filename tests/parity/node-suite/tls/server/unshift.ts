import { readFileSync } from "node:fs";
import type { AddressInfo } from "node:net";
import tls from "node:tls";

// unshift() on both sockets of a TLS connection.
const pem = (name: string) => readFileSync(new URL(`../fixtures/${name}`, import.meta.url));
const options = { key: pem("localhost-key.pem"), cert: pem("localhost-cert.pem") };

const collect = (name: string, socket: tls.TLSSocket) => {
  let all = "";
  socket.on("data", (chunk) => (all += chunk));
  return new Promise<void>((resolve) =>
    socket.on("end", () => {
      console.log(name, "received", all);
      resolve();
    }),
  );
};

type Read = (socket: tls.TLSSocket, name: string) => Promise<unknown>;

const reads: [string, Read][] = [
  [
    "handed over",
    async (socket, name) => {
      const chunk: Buffer = await new Promise((resolve) =>
        socket.once("data", (chunk) => {
          socket.pause();
          resolve(chunk);
        }),
      );
      socket.unshift(chunk.subarray(5));
      console.log(name, "returns", socket.unshift("é", "latin1"), socket.readableLength);
      const done = collect(name, socket);
      socket.resume();
      await done;
    },
  ],
  [
    "inside data",
    async (socket, name) => {
      let first = true;
      socket.on("data", (chunk) => {
        console.log(name, String(chunk));
        if (first) {
          first = false;
          socket.unshift(new Uint8Array(chunk.subarray(5)));
          console.log(name, "after");
        }
      });
      await new Promise((resolve) => socket.on("end", resolve));
    },
  ],
  [
    "readable",
    async (socket, name) => {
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
          }
        }
      });
      await new Promise((resolve) => socket.on("end", resolve));
      console.log(name, seen.join(" "));
    },
  ],
  [
    "after end",
    async (socket, name) => {
      socket.resume();
      await new Promise<void>((resolve) => {
        socket.on("error", (error: NodeJS.ErrnoException) => {
          console.log(name, error.code, error.message);
          resolve();
        });
        socket.on("end", () => console.log(name, "returns", socket.unshift("late")));
      });
    },
  ],
];

const send = (socket: tls.TLSSocket) => {
  socket.on("error", () => {});
  socket.write("HEAD|BODY");
  setTimeout(() => socket.end("|TAIL"), 100);
};

for (const [name, read] of reads) {
  for (const side of ["client", "server"]) {
    await new Promise<void>((resolve) => {
      const label = `${side} ${name}`;
      const server = tls.createServer(options, async (socket) => {
        if (side === "client") return send(socket.resume());
        await read(socket, label);
        socket.destroy();
      });
      server.listen(0, "127.0.0.1", () => {
        const { port } = server.address() as AddressInfo;
        const client = tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false }, async () => {
          if (side === "server") return send(client.resume());
          await read(client, label);
          client.destroy();
        });
        client.on("close", () => server.close(() => resolve()));
      });
    });
  }
}
