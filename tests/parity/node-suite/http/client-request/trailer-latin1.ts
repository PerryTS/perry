// The trailers of a request leave as Latin-1, as its head does.
import http from "node:http";
import net from "node:net";

const server = net.createServer((socket) => {
  let seen = "";
  socket.on("data", (data) => {
    seen += data.toString("latin1");
    if (!seen.includes("\r\n0\r\n") || !seen.endsWith("\r\n\r\n")) return;
    console.log(JSON.stringify(seen.split("\r\n").filter((line) => /^(x-|\d)/i.test(line))));
    socket.end("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
  });
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as net.AddressInfo;

for (const trailers of [{ "X-T": "caf\u00e9" }, [["X-T", "\u00ff"], ["X-U", "plain"]]] as any[]) {
  await new Promise<void>((done) => {
    const headers = { "X-H": "caf\u00e9", Trailer: "X-T" };
    const request = http.request({ host: "127.0.0.1", port, method: "POST", agent: false, headers });
    request.on("response", (response) => response.resume().on("end", done));
    request.write("a");
    request.addTrailers(trailers);
    request.end();
  });
}
server.close();
