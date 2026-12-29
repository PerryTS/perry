// A buffered answer arrives whole and in order behind its head, whatever its
// size, its kind and the speed of the client.
import { createHash } from "node:crypto";
import * as http from "node:http";
import * as net from "node:net";

const hash = (bytes: Buffer) => createHash("sha256").update(bytes).digest("hex").slice(0, 16);

function body(size: number, seed: number): Buffer {
  const bytes = Buffer.alloc(size);
  for (let i = 0; i < size; i++) bytes[i] = (i * 7 + (i >> 8) + seed) & 255;
  return bytes;
}

const sizes = [0, 1, 4095, 4096, 4097, 81000, 8 * 1024 * 1024];
const kinds = ["bytes", "view", "text", "latin1-head", "two-parts"];

const server = http.createServer((req, res) => {
  const [, kind, size] = req.url!.split("/");
  const bytes = body(Number(size), kind.length);
  if (kind === "bytes") {
    res.writeHead(200, { "Content-Length": String(bytes.length) });
    res.end(bytes);
  } else if (kind === "view") {
    const larger = Buffer.concat([Buffer.from("before"), bytes, Buffer.from("after")]);
    res.end(larger.subarray(6, 6 + bytes.length));
  } else if (kind === "text") {
    res.end("\u00e9x".repeat(bytes.length / 3));
  } else if (kind === "latin1-head") {
    res.setHeader("X-Name", "caf\u00e9");
    res.end(bytes);
  } else {
    res.write(bytes.subarray(0, bytes.length >> 1));
    res.end(bytes.subarray(bytes.length >> 1));
  }
});

function get(port: number, agent: http.Agent, method: string, path: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const req = http.request({ port, host: "127.0.0.1", agent, method, path }, (res) => {
      const parts: Buffer[] = [];
      res.on("data", (part: Buffer) => parts.push(part));
      res.on("end", () => {
        const all = Buffer.concat(parts);
        const name = res.headers["x-name"] ?? "-";
        resolve(`${res.headers["content-length"] ?? "none"} ${all.length} ${hash(all)} ${name}`);
      });
    });
    req.on("error", reject);
    req.end();
  });
}

/** Several requests at once on one connection, read only after a pause. */
function pipelined(port: number): Promise<string> {
  return new Promise((resolve, reject) => {
    const socket = net.connect(port, "127.0.0.1", () => {
      socket.pause();
      const paths = [100, 3000000, 5, 81000, 2000000];
      const last = paths.length - 1;
      socket.write(
        paths
          .map((size, i) => {
            const connection = i === last ? "close" : "keep-alive";
            return `GET /bytes/${size} HTTP/1.1\r\nHost: x\r\nConnection: ${connection}\r\n\r\n`;
          })
          .join(""),
      );
      setTimeout(() => socket.resume(), 50);
    });
    const parts: Buffer[] = [];
    socket.on("data", (part: Buffer) => parts.push(part));
    socket.on("error", reject);
    socket.on("end", () => {
      let rest = Buffer.concat(parts);
      const seen: string[] = [];
      while (rest.length > 0) {
        const end = rest.indexOf("\r\n\r\n") + 4;
        const length = Number(/content-length: (\d+)/i.exec(rest.toString("latin1", 0, end))![1]);
        seen.push(`${length} ${hash(rest.subarray(end, end + length))}`);
        rest = rest.subarray(end + length);
      }
      resolve(seen.join(", "));
    });
  });
}

server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as net.AddressInfo;
  const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });
  for (const kind of kinds) {
    for (const size of sizes) {
      console.log(kind, size, await get(port, agent, "GET", `/${kind}/${size}`));
    }
  }
  console.log("HEAD", await get(port, agent, "HEAD", "/bytes/81000"));
  console.log("pipelined", await pipelined(port));
  agent.destroy();
  server.close();
});
