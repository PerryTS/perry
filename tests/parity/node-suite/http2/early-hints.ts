// `writeEarlyHints()` of the compat API sends a 103 block of headers, and says
// whether it did.
import http2 from "node:http2";

const link = "</a.css>; rel=preload";
const server = http2.createServer((_: any, response: any) => {
  const hint = (hints: any) => {
    try {
      console.log(response.writeEarlyHints(hints));
    } catch (error: any) {
      console.log(error.code);
    }
  };
  hint({ link, "X-Trace": "1", list: ["a", "b"] });
  hint({ link: [link, "</b.js>; rel=preload"] });
  hint({ link: [] });
  hint({});
  hint({ link: "a.css" });
  hint(1);
  response.write("x");
  hint({ link });
  response.end();
});
server.listen(0, "127.0.0.1", () => {
  const session = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const request = session.request({ ":path": "/" });
  request.on("headers", (headers: any) =>
    console.log(headers[":status"], headers.link, headers["x-trace"], headers.list));
  request.on("response", (headers: any) => console.log("response", headers[":status"]));
  request.resume();
  request.on("close", () => {
    session.close();
    server.close();
  });
  request.end();
});
