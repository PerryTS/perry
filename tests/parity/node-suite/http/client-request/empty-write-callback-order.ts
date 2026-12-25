// The callbacks of write() and end() run in call order, empty chunks included.
import http from "node:http";

const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (chunk) => (body += chunk));
  req.on("end", () => res.end(body));
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as any).port;

const sequences: Record<string, string[]> = {
  between: ["a", "", "b"],
  "two in a row": ["a", "", "", "b"],
  first: ["", "a", "b"],
  last: ["a", "b", ""],
  mixed: ["", "a", "", "b", ""],
  "only empty": ["", ""],
};

const forms: Record<string, (req: any, write: () => void, end: () => void) => void> = {
  "before the socket": (_req, write, end) => {
    write();
    end();
  },
  corked: (req, write, end) => {
    req.cork();
    write();
    req.uncork();
    end();
  },
  "corked until end": (req, write, end) => {
    req.cork();
    write();
    end();
  },
  connected: (req, write, end) => {
    req.on("socket", (socket: any) =>
      socket.on("connect", () => {
        write();
        end();
      }),
    );
  },
  "connected, end later": (req, write, end) => {
    req.on("socket", (socket: any) =>
      socket.on("connect", () => {
        write();
        setImmediate(end);
      }),
    );
  },
};

for (const [form, send] of Object.entries(forms)) {
  for (const [name, chunks] of Object.entries(sequences)) {
    const order: string[] = [];
    let body = "";
    await new Promise<void>((done) => {
      let open = 2;
      const over = () => --open === 0 && done();
      const req = http.request({ host: "127.0.0.1", port, method: "POST", agent: false }, (res) => {
        res.on("data", (chunk) => (body += chunk));
        res.on("end", over);
      });
      const write = () =>
        chunks.forEach((chunk, i) => req.write(chunk, () => order.push(`${i}:${chunk || "-"}`)));
      const end = () =>
        req.end(() => {
          order.push("end");
          over();
        });
      send(req, write, end);
    });
    console.log(`${form}, ${name}: ${order.join(" ")} | ${body}`);
  }
}
server.close();
