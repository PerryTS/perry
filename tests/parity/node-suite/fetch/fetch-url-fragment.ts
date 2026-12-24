import { createServer } from "node:http";

const server = createServer((req, res) => {
  if (req.url === "/start") {
    res.writeHead(302, { Location: "/end?q=%23#target" });
  }
  res.end("ok");
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const origin = "http://127.0.0.1:" + (server.address() as any).port;
try {
  const direct = await fetch(origin + "/a%23b?q=%23#part");
  console.log("direct", direct.url.slice(origin.length));
  const request = new Request(origin + "/start#original");
  const followed = await fetch(request);
  console.log("request", request.url.slice(origin.length));
  console.log("follow", followed.redirected, followed.url.slice(origin.length));
  const manual = await fetch(request, { redirect: "manual" });
  console.log("manual", manual.url.slice(origin.length), manual.headers.get("location"));
} finally {
  server.close();
}
