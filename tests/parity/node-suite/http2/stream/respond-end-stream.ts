// A response that ends with its head says nothing of a length.
import * as http2 from "node:http2";

const server = http2.createServer();
server.on("stream", (stream) => stream.respond({ ":status": 200, "x-a": "1" }, { endStream: true }));
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const req = client.request({ ":path": "/" });
  req.on("response", (headers, flags) => console.log(Object.keys(headers).join(), flags));
  req.resume();
  req.on("close", () => { client.close(); server.close(); });
});
