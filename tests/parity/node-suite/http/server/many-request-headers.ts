// Requests with more lines than a browser sends: names that come again on the
// next request with other values, repeated lines, and names on the way out.
import http from "node:http";
import net from "node:net";

const server = http.createServer((req, res) => {
  const { host, ...headers } = req.headers;
  const names = Object.keys(headers);
  const seen = {
    count: names.length,
    raw: req.rawHeaders.length,
    last: req.rawHeaders.slice(-2),
    sum: names.reduce((sum, name) => sum + String(headers[name]).length, 0),
    joined: headers["x-5"],
    single: headers["user-agent"],
    cookies: headers.cookie,
    set: headers["set-cookie"],
    distinct: req.headersDistinct["x-5"],
    order: names.slice(0, 3),
  };
  for (let i = 0; i < 20; i++) res.setHeader("X-Out-" + i, "v" + i);
  res.setHeader("x-out-3", ["again", "twice"]);
  res.removeHeader("X-OUT-4");
  res.setHeader("Set-Cookie", ["a=1", "b=2"]);
  for (const [name, value] of [["bad name", "v"], ["X-Bad", "a\r\nInjected: 1"]]) {
    try { res.setHeader(name, value); } catch (error) { console.log((error as NodeJS.ErrnoException).code); }
  }
  res.end(JSON.stringify(seen));
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as net.AddressInfo;

function exchange(lines: string[]): Promise<string> {
  return new Promise((done, fail) => {
    const socket = net.connect(port, "127.0.0.1", () => socket.write(["GET / HTTP/1.1", "Host: h", ...lines, "", ""].join("\r\n")));
    let text = "";
    socket.on("data", (part) => (text += part)).on("error", fail).on("close", () => done(text));
  });
}
const lines = (count: number, value: string) => ["Connection: close", ...Array.from({ length: count }, (_, i) => `X-${i}: ${value}${i}`)];
for (const count of [40, 60, 62, 63, 90]) {
  for (const value of ["one", "two", "three", "a longer value of the fourth request "]) {
    const text = await exchange(lines(count, value));
    console.log(count, text.slice(text.indexOf("\r\n\r\n") + 4).replace(/^\w+\r\n|\r\n0\r\n\r\n$/g, ""));
  }
}
const repeated = [...lines(40, "v"), "x-5: more", "User-Agent: first", "user-agent: second", "Cookie: a=1", "cookie: b=2", "Set-Cookie: c=3", "set-cookie: d=4"];
for (let i = 0; i < 4; i++) {
  const text = await exchange(repeated);
  if (i === 3) console.log(text.replace(/(Date|Content-Length): .*\r\n/g, ""));
}
server.close();
