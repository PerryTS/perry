import * as http from "node:http";

// A head and a body that the socket does not take in one write: they arrive in
// order and whole, end() calls back once, and the next answer on the same
// connection follows them.
const SIZE = 6 * 1024 * 1024 + 7;
const body = Buffer.alloc(SIZE);
for (let i = 0; i < SIZE; i++) body[i] = (i * 31 + (i >> 8)) & 255;
let ended = 0;
const lengths: number[] = [];

const server = http.createServer((req, res) => {
  const answer = req.url === "/large" ? body : Buffer.from("small");
  res.writeHead(200, { "Content-Length": answer.length, "X-Url": req.url! });
  res.end(answer, () => ended++);
  lengths.push(answer.length);
});
const agent = new http.Agent({ keepAlive: true, maxSockets: 1 });

function get(port: number, path: string, next: () => void) {
  http.get({ port, host: "127.0.0.1", path, agent }, (res) => {
    let at = 0;
    let wrong = 0;
    // The reader starts late; 6 MiB is more than a socket takes in one write.
    res.pause();
    setTimeout(() => res.resume(), 50);
    res.on("data", (chunk: Buffer) => {
      for (let i = 0; i < chunk.length; i++) {
        const expected = path === "/large" ? body[at + i] : "small".charCodeAt(at + i);
        if (chunk[i] !== expected) wrong++;
      }
      at += chunk.length;
    });
    res.on("end", () => {
      console.log(path, res.statusCode, res.headers["x-url"], at, "wrong bytes", wrong);
      setTimeout(next, 20);
    });
  });
}

server.listen(0, "127.0.0.1", () => {
  const port = (server.address() as any).port;
  get(port, "/large", () =>
    get(port, "/small", () =>
      get(port, "/large", () => {
        console.log("end callbacks", ended, "of", lengths.length);
        agent.destroy();
        server.close(() => console.log("closed"));
      }),
    ),
  );
});
