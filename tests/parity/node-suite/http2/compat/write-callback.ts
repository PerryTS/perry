// A compat response calls the callback of each `write()`, so a handler can end
// the answer from it.
import http2 from "node:http2";

const cases: Record<string, (response: any) => void> = {
  "/ends": (r) => r.write("a", () => r.end("z")),
  "/chain": (r) => r.write("a", () => r.write("b", "utf8", () => r.end("c"))),
  "/late": (r) => {
    r.write("a", () => console.log("written"));
    setTimeout(() => r.end("z"), 20);
  },
};
const server = http2.createServer((request, response) => {
  if (request.url === "/typed") response.write("a", () => response.end("z"));
  else cases[request.url]!(response);
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
for (const path of [...Object.keys(cases), "/typed"])
  await new Promise<void>((done) => {
    const stream = client.request({ ":path": path });
    let text = "";
    stream.on("data", (chunk) => (text += chunk));
    stream.on("end", () => (console.log(path, text), done()));
    stream.end();
  });
client.close();
server.close();
