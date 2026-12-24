// The head of a response to HEAD, or of a 204, leaves although the handler
// writes a body or adds trailers.
import * as http2 from "node:http2";

const server = http2.createServer((req, res) => {
  res.setHeader("x-seen", "yes");
  if (req.url!.startsWith("/204")) res.statusCode = 204;
  if (req.url!.endsWith("trailers")) {
    res.addTrailers({ "x-t": "1" });
    return void res.end("body");
  }
  res.write("body");
  if (req.url === "/twice") res.write("more");
  res.end(req.url === "/end" ? "last" : undefined);
});
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const requests = [["GET", "/"], ["HEAD", "/"], ["HEAD", "/twice"], ["HEAD", "/end"], ["GET", "/204"],
    ["HEAD", "/trailers"], ["GET", "/204-trailers"], ["GET", "/trailers"]];
  const next = () => {
    const request = requests.shift();
    if (!request) {
      client.close();
      return void server.close(() => console.log("closed"));
    }
    const stream = client.request({ ":method": request[0], ":path": request[1] });
    let answer = "no response";
    let size = 0;
    stream.on("response", (headers) => { answer = `${headers[":status"]} ${headers["x-seen"]}`; });
    stream.on("data", (chunk) => { size += chunk.length; });
    stream.on("close", () => {
      console.log(...request, answer, size, stream.rstCode);
      next();
    });
    stream.end();
  };
  next();
});
