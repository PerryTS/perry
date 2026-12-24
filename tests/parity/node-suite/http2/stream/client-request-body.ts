// The body of a client's request goes out as it is written.
import * as http2 from "node:http2";

const server = http2.createServer((req, res) => {
  let size = 0;
  req.on("data", (chunk) => { size += chunk.length; });
  req.on("end", () => res.end(`${req.url} ${size}`));
});

server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const post = (path: string, send: (req: http2.ClientHttp2Stream) => void) =>
    new Promise<string>((resolve) => {
      const req = client.request({ ":method": "POST", ":path": path });
      let body = "";
      req.setEncoding("utf8");
      req.on("data", (chunk) => { body += chunk; });
      req.on("close", () => resolve(`${body} code ${req.rstCode}`));
      send(req);
    });

  // Before the session connects, and after.
  for (let round = 0; round < 2; round++) {
    console.log(await post("/steps", (req) => {
      req.write("aaaaa");
      setTimeout(() => {
        req.write("bbb");
        setTimeout(() => req.end("cc"), 10);
      }, 10);
    }));
    console.log(await post("/write-end", (req) => {
      req.write("hello");
      req.write("world");
      req.end();
    }));
    console.log(await post("/end-only", (req) => req.end("hello")));
    console.log(await post("/empty", (req) => req.end(() => console.log("end callback"))));
  }

  const order: string[] = [];
  console.log(await post("/callbacks", (req) => {
    req.on("finish", () => order.push("finish"));
    req.write("one", () => order.push("write 1"));
    req.write("two", "utf8", () => order.push("write 2"));
    req.end("three", () => order.push("end"));
  }));
  console.log(order.join());

  // More than every window, on several streams at once.
  const chunk = Buffer.alloc(50_000, "x");
  const answers = await Promise.all([1, 2, 3, 4].map((n) => post(`/large/${n}`, (req) => {
    let left = 20;
    const next = () => {
      while (left > 0) {
        left--;
        if (!req.write(chunk)) return void req.once("drain", next);
      }
      req.end();
    };
    next();
  })));
  console.log(answers.join("\n"));
  client.close();
  server.close(() => console.log("closed"));
});
