import http from "node:http";
import net from "node:net";

// The names, order and values of response headers, on the getters, in
// `_header` and as bytes on the wire.
const many = Array.from({ length: 20 }, (_, i) => `X-Many-${String.fromCharCode(97 + i)}`);

const cases: Record<string, (res: any) => void> = {
  plain(res) {
    res.setHeader("Content-Type", "text/plain");
    res.setHeader("X-Number", 12);
    res.setHeader("X-Fraction", 1.5);
    res.setHeader("X-Large", 1e21);
    res.setHeader("X-Zero", -0);
    res.setHeader("X-Empty", "");
    res.setHeader("X-Latin", "caf\u00e9");
    res.end("ok");
  },
  ownLengthAndDate(res) {
    res.setHeader("Content-Length", 2);
    res.setHeader("date", "today");
    res.setHeader("X-After", "a");
    res.end("ok");
  },
  mutatedAfterGetHeaders(res) {
    res.setHeader("X-One", "1");
    res.setHeader("X-List", ["a", "b"]);
    const before = res.getHeaders();
    console.log(Object.getPrototypeOf(before), JSON.stringify(before));
    before["x-one"] = "changed";
    before["x-new"] = "new";
    delete before["x-list"];
    console.log(res.getHeader("x-one"), res.hasHeader("x-new"), res.getHeader("X-LIST"));
    res.setHeader("X-ONE", "2");
    res.setHeader("X-Two", "2");
    console.log(JSON.stringify(before), JSON.stringify(res.getHeaders()));
    res.end("ok");
  },
  overwriteRemoveAppend(res) {
    res.setHeader("X-A", "1");
    res.setHeader("X-B", "2");
    res.setHeader("X-C", "3");
    res.setHeader("x-b", "two");
    res.removeHeader("X-a");
    res.appendHeader("X-c", "4");
    res.appendHeader("Set-Cookie", "a=1");
    res.appendHeader("set-cookie", ["b=2", "c=3"]);
    res.setHeader("X-A", "again");
    console.log(res.getHeaderNames(), res.getHeader("x-c"), res.hasHeader("X-B"));
    res.end("ok");
  },
  manyNames(res) {
    for (const name of many) res.setHeader(name, name.length);
    for (let i = 0; i < many.length; i += 3) res.removeHeader(many[i].toUpperCase());
    res.setHeader(many[1].toUpperCase(), "last");
    res.setHeader(many[0], "back");
    console.log(res.getHeaderNames().join(), many.map((n) => res.hasHeader(n) ? 1 : 0).join(""));
    res.end("ok");
  },
  indexNames(res) {
    res.setHeader("b", "b");
    res.setHeader("10", "ten");
    res.setHeader("9", "nine");
    res.setHeader("09", "text");
    console.log(res.getHeaderNames());
    res.end("ok");
  },
  writeHeadMerges(res) {
    res.setHeader("X-Kept", "1");
    res.setHeader("X-Replaced", "old");
    res.writeHead(201, { "x-replaced": "new", "X-Added": 3 });
    console.log(JSON.stringify(res.getHeaders()));
    res.end("ok");
  },
  streamed(res) {
    res.setHeader("X-Stream", "yes");
    res.write("o");
    res.end("k");
  },
  objectValue(res) {
    res.setHeader("X-Object", { toString: () => "text" });
    res.end("ok");
  },
  noDate(res) {
    res.sendDate = false;
    res.setHeader("X-Last", "z");
    res.end("ok");
  },
  notModified(res) {
    res.statusCode = 304;
    res.setHeader("ETag", '"x"');
    res.end();
  },
  refused(res) {
    for (const [name, value] of [["bad name", "x"], ["X-A", "a\nb"], ["X-A", undefined], ["", "x"]]) {
      try {
        res.setHeader(name, value);
      } catch (error: any) {
        console.log(error.code, error.message);
      }
    }
    console.log(res.getHeaderNames());
    res.end("ok");
    try {
      res.setHeader("X-Late", "1");
    } catch (error: any) {
      console.log(error.code);
    }
  },
};

// The program's own fields, in order; the generated ones are not under test.
// HEADER_BYTES=raw prints every byte but the time.
const raw = process.env.HEADER_BYTES === "raw";
const generated = /^(?:Date|Connection|Content-Length|Transfer-Encoding): .*\r\n/gm;
const stable = (head: string) =>
  raw ? head.replace(/^Date: .* GMT/gm, "Date: now") : head.replace(generated, "");

const server = http.createServer((req, res: any) => {
  cases[req.url!.slice(1)](res);
  console.log("_header", JSON.stringify(stable(res._header)));
});
server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as net.AddressInfo;
  for (const name of Object.keys(cases)) {
    console.log("==", name);
    const bytes = await new Promise<Buffer>((resolve, reject) => {
      const parts: Buffer[] = [];
      const socket = net.connect(port, "127.0.0.1", () => {
        socket.write(`GET /${name} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n`);
      });
      socket.on("data", (part) => parts.push(part));
      socket.on("end", () => resolve(Buffer.concat(parts)));
      socket.on("error", reject);
    });
    console.log(JSON.stringify(stable(bytes.toString("latin1"))));
  }
  server.close();
});
