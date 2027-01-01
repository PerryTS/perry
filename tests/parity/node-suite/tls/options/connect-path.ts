// tls.connect to a Unix socket or a Windows named pipe, in both forms. The path
// wins over a port, and the certificate is that of "localhost" without a host.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import * as tls from "node:tls";

const fixture = new URL("../fixtures/", import.meta.url);
const key = fs.readFileSync(new URL("localhost-key.pem", fixture));
const cert = fs.readFileSync(new URL("localhost-cert.pem", fixture));
const windows = process.platform === "win32";
const dir = windows ? "" : fs.mkdtempSync(path.join(os.tmpdir(), "tls-path-"));
const name = windows ? `\\\\.\\pipe\\tls-path-${process.pid}` : path.join(dir, "s");

const server = tls.createServer({ key, cert }, (socket) => {
  socket.on("data", (data) => socket.end(`got ${data} for ${(socket as any).servername || "no name"}`));
});
const talk = (label: string, open: (secure: () => void) => tls.TLSSocket) =>
  new Promise<void>((resolve) => {
    let text = "";
    const client = open(() => {
      console.log(label, "secure", client.authorized);
      client.write(label);
    });
    client.setEncoding("utf8");
    client.on("data", (data) => (text += data));
    client.on("error", (error: any) => console.log(label, "error", error.code));
    client.on("close", () => {
      console.log(label, text);
      resolve();
    });
  });

server.listen(name, async () => {
  await talk("options", (secure) => tls.connect({ path: name, ca: cert }, secure));
  await talk("path first", (secure) => tls.connect({ path: name, port: 1, ca: cert } as any, secure));
  await talk("string", (secure) => tls.connect(name as any, { ca: cert } as any, secure));
  await talk("refused", (secure) => tls.connect({ path: name }, secure));
  server.close(() => {
    if (dir) fs.rmSync(dir, { recursive: true });
    const missing = tls.connect({ path: windows ? "\\\\.\\pipe\\tls-none" : "/nowhere/tls-none" });
    missing.on("error", (error: any) => {
      console.log(error.code, error.syscall, error.message, error.address, error.port);
    });
  });
});
