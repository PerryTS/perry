// Node's header rules for names that need normalizing: two spellings of a
// single-value field are refused, and an empty name is left out.
import * as http2 from "node:http2";

const server = http2.createServer();
server.on("stream", (stream, headers) => {
  console.log("server", headers["x-a"]);
  try {
    stream.respond({ "Content-Type": "a", "content-type": "b" });
  } catch (error: any) {
    console.log(error.code);
  }
  stream.respond({ ":status": 200, "": "ignored" });
  stream.end("ok");
});
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  for (const bad of [{ "Content-Type": "a", "content-type": "b" }, { ":path": "/a", ":Path": "/b" }]) {
    try {
      client.request(bad).close();
      console.log("no error");
    } catch (error: any) {
      console.log(error.code);
    }
  }
  const req = client.request({ "x-a": ["1", "2"], "": "ignored" });
  console.log("sent", (req.sentHeaders as any)[""]);
  req.on("response", (headers) => console.log("client", headers[":status"], "" in headers));
  req.resume();
  req.on("close", () => { client.close(); server.close(); });
});
