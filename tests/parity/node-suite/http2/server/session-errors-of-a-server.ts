// What a peer does wrong reaches the socket, `'sessionError'` and the session.
import * as http2 from "node:http2";
import * as net from "node:net";

const preface = "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0";
const cases: [string, string | null][] = [
  ["not http2", "GET / HTTP/1.1\r\nHost: x\r\n\r\nxxxxxxxxxxxxxxxxxxxxxxxx"],
  ["data on stream 0", preface + "\0\0\x01\0\0\0\0\0\0x"],
  ["bad header block", preface + "\0\0\x01\x01\x05\0\0\0\x01\xff"],
  ["window overflow", preface + "\0\0\x04\x08\0\0\0\0\0\x7f\xff\xff\xff"],
  ["reset", null],
  ["left alone", ""],
];

function next(): void {
  const one = cases.shift();
  if (!one) return;
  const [name, bytes] = one;
  const log: string[] = [];
  const server = http2.createServer();
  server.on("sessionError", (e: any, s: any) => {
    log.push(`sessionError ${e.code} ${e.message} ${s.destroyed}`);
  });
  let client: net.Socket;
  server.on("session", (session: any) => {
    session.socket.on("error", (e: any) => log.push(`socket ${e.code}`));
    session.on("error", (e: any) => {
      log.push(`session ${e.code} ${e.code === "ERR_HTTP2_ERROR" ? e.errno : e.syscall}`);
    });
    session.on("close", () => {
      console.log(`${name}: ${log.join(", ")}`);
      server.close(next);
    });
    if (bytes === null) session.on("remoteSettings", () => client.resetAndDestroy());
    if (bytes === "") session.on("remoteSettings", () => client.end());
  });
  server.listen(0, "127.0.0.1", () => {
    client = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1", () => {
      client.write(bytes || preface, "latin1");
    });
    client.on("error", () => {});
    client.resume();
  });
}
next();
