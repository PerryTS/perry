import { readFileSync } from "node:fs";
import http2 from "node:http2";

// A session whose socket the program destroys closes after the socket's own
// 'close' listeners. With an error, the session has it and closes first.
const fixture = (name: string) => readFileSync(new URL(`../../tls/fixtures/${name}`, import.meta.url));
const wait = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));

async function run(secure: boolean, when: "in the request" | "later" | "idle", error?: Error) {
  const log: string[] = [];
  const server: any = secure
    ? http2.createSecureServer({ key: fixture("localhost-key.pem"), cert: fixture("localhost-cert.pem") })
    : http2.createServer();
  let socket: any;
  let closed: () => void;
  const both = new Promise<void>((done) => (closed = done));
  let left = 2;
  const end = (line: string) => {
    log.push(line);
    if (--left === 0) closed();
  };
  server.on("sessionError", (error: any) => log.push(`sessionError ${error.message}`));
  server.on("session", (session: any) => {
    session.on("error", (error: any) => log.push(`session error ${error.message}`));
    socket = session.socket;
    session.on("close", () => end(`session close, destroyed ${session.destroyed}`));
  });
  server.on(secure ? "secureConnection" : "connection", (raw: any) => {
    raw.on("close", (hadError: boolean) => end(`socket close ${hadError}`));
    socket = raw;
  });
  let streamEnd = "";
  server.on("stream", (stream: any) => {
    stream.on("error", (error: any) => log.push(`stream error ${error.message}`));
    stream.on("aborted", () => log.push("stream aborted"));
    stream.on("close", () => (streamEnd = `stream closed ${stream.destroyed}`));
    if (when === "in the request") return socket.destroy(error);
    stream.respond();
    if (when === "idle") stream.end("x");
    setTimeout(() => socket.destroy(error), 50);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const scheme = secure ? "https" : "http";
  const client = http2.connect(`${scheme}://127.0.0.1:${server.address().port}`, { rejectUnauthorized: false });
  client.on("error", () => {});
  const request = client.request({ ":path": "/" });
  request.on("error", () => {});
  request.resume();
  await both;
  await wait(10);
  console.log(`${secure ? "secure" : "plain"}, ${when}:`, [...log, streamEnd].join("; "));
  client.destroy();
  await new Promise<void>((done) => server.close(() => done()));
}

for (const secure of [false, true]) {
  await run(secure, "in the request");
  await run(secure, "later");
  await run(secure, "idle");
  await run(secure, "later", new Error("boom"));
}
