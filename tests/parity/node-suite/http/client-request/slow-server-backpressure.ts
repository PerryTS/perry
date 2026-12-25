// A large upload to a server that reads slowly: `write()` answers false, 'drain'
// comes, and little of the body is held.
import http from "node:http";

let got = 0;
const server = http.createServer((request, response) => {
  request.on("data", (data) => {
    got += data.length;
    request.pause();
    setImmediate(() => request.resume());
  });
  request.on("end", () => response.end(String(got)));
});
await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready));
const request = http.request({
  host: "127.0.0.1",
  port: (server.address() as any).port,
  method: "POST",
  agent: false,
});
const chunk = Buffer.alloc(1 << 20, 97);
const total = 40;
let sent = 0;
let drains = 0;
let written = 0;
let most = 0;
const pump = () => {
  while (sent < total) {
    sent++;
    const more = request.write(chunk, () => written++);
    most = Math.max(most, request.writableLength);
    if (!more) return;
  }
  request.end();
};
request.on("drain", () => {
  drains++;
  pump();
});
const body = await new Promise<string>((done) => {
  request.on("response", (response) => {
    let text = "";
    response.on("data", (data) => (text += data));
    response.on("end", () => done(text));
  });
  pump();
});
console.log(body, drains === total, written, most < 3 << 20);
server.close();
