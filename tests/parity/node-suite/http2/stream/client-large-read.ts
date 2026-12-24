// A read of more than is buffered gets its bytes once they came, and a body
// that contradicts its content-length fails its request.
import * as http2 from "node:http2";

const size = 1 << 20;
const server = http2.createServer((req, res) => {
  if (req.url === "/length") {
    req.on("error", () => {});
    req.on("end", () => res.end());
    return void req.resume();
  }
  res.stream.on("error", () => {});
  res.write("head");
  const sent = res.stream.sentHeaders as any;
  console.log("sent", res.stream.headersSent, sent[":status"]);
  setTimeout(() => res.end(Buffer.alloc(3 * size, "x")), 20);
});
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const req = client.request({ ":path": "/" });
  const read = () => {
    const chunk = req.read(2 * size);
    if (chunk === null) return;
    console.log("read", chunk.length);
    req.off("readable", read);
    let rest = 0;
    req.on("data", (data) => (rest += data.length));
    req.on("end", () => console.log("rest", rest));
    req.resume();
  };
  // By now the default read-ahead is full.
  setTimeout(() => {
    req.on("readable", read);
    read();
  }, 150);
  req.on("close", () => {
    const short = client.request({ ":path": "/length", ":method": "POST", "content-length": 5 });
    short.on("error", (error: any) => console.log("error", error.code, error.message));
    short.on("close", () => {
      console.log("close", short.rstCode);
      client.close();
      server.close();
    });
    short.resume();
    short.end("abc");
  });
});
