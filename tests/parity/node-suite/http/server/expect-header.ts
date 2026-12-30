// What an Expect header does, over http, https and the HTTP/1 side of an http2
// server, seen by a raw client:
// HTTP/1.1 with 100-continue gets "100 Continue", any other value the answer
// 417 or the 'checkExpectation' listener, and HTTP/1.0 is not asked. The body
// is taken off the connection each time, so the request behind it is answered.
import http from "node:http";
import http2 from "node:http2";
import https from "node:https";
import net from "node:net";
import tls from "node:tls";
import { readFileSync } from "node:fs";

let log: string[] = [];
const listener = (name: string) => (req: http.IncomingMessage, res: http.ServerResponse) => {
  if (req.url === "/next") { res.end("next"); return; }
  log.push(name);
  if (name === "checkContinue") res.writeContinue();
  let body = "";
  req.on("data", (part) => { body += part; });
  req.on("end", () => { log.push(`body ${JSON.stringify(body)}`); res.end(name); });
};

const values: Record<string, string[]> = {
  "none": [],
  "100-continue": ["100-continue"],
  "in capitals": ["100-CONTINUE"],
  "in a list": ["other, 100-continue"],
  "with a parameter": ["100-continue;q=1"],
  "after a dash": ["x-100-continue"],
  "first of two": ["100-continue", "other"],
  "last of two": ["other", "100-continue"],
  "another": ["something-else"],
  "two others": ["one", "two"],
  "empty": [""],
  "in a longer word": ["x100-continue"],
  "in a longer word, too": ["100-continued"],
};

async function exchange(secure: boolean, port: number, version: string, expect: string[], late: boolean) {
  log = [];
  const socket = secure
    ? tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false, ALPNProtocols: ["http/1.1"] })
    : net.connect(port, "127.0.0.1");
  let text = "";
  let changed = () => {};
  let closed = false;
  socket.on("data", (part) => { text += part; changed(); });
  socket.on("error", () => {});
  socket.on("close", () => { closed = true; changed(); });
  const until = async (done: () => boolean) => {
    while (!closed && !done()) await new Promise<void>((resolve) => { changed = resolve; });
  };
  await new Promise((done) => socket.once(secure ? "secureConnect" : "connect", done));
  const head = [`POST / HTTP/${version}`, "Host: x", "Content-Length: 3", ...expect.map((value) => `Expect: ${value}`)];
  const next = version === "1.1" ? "GET /next HTTP/1.1\r\nHost: x\r\n\r\n" : "";
  if (late) {
    socket.write(head.join("\r\n") + "\r\n\r\n");
    // As a client does: the body follows "100 Continue", or a short wait.
    await Promise.race([until(() => text !== ""), new Promise((done) => setTimeout(done, 20))]);
    socket.write("abc" + next);
  } else {
    socket.write(head.join("\r\n") + "\r\n\r\nabc" + next);
  }
  await until(() => text.endsWith("next"));
  socket.destroy();
  const answers = [...text.matchAll(/HTTP\/1\.1 (\d+ [A-Za-z ]+)\r\n/g)].map((m) => m[1]);
  if (next && !text.endsWith("next")) answers.push("cut off");
  return `${log.join(", ")} | ${answers.join(", ")}`;
}

const files = "tests/parity/node-suite/tls/fixtures/localhost-";
const identity = { cert: readFileSync(`${files}cert.pem`), key: readFileSync(`${files}key.pem`) };
const create: Record<string, () => net.Server> = {
  http: () => http.createServer(listener("request")),
  https: () => https.createServer(identity, listener("request")),
  http2: () => http2.createSecureServer({ ...identity, allowHTTP1: true }, listener("request") as any),
};
for (const kind of Object.keys(create)) {
  const secure = kind !== "http";
  for (const events of [[], ["checkContinue"], ["checkExpectation"]]) {
    if (kind === "http2" && events.includes("checkContinue")) continue;
    const server = create[kind]();
    for (const event of events) server.on(event, listener(event));
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
    const { port } = server.address() as net.AddressInfo;
    for (const version of ["1.1", "1.0"]) {
      for (const name of Object.keys(values)) {
        for (const late of secure ? [true] : [false, true]) {
          const result = await exchange(secure, port, version, values[name], late);
          console.log(kind, events.join() || "no listener", version, name, late ? "late" : "at once", "|", result);
        }
      }
    }
    await new Promise<void>((done) => { server.close(() => done()); });
  }
}

// An upgrade that no listener takes is an ordinary request: the answer does not
// wait for the body that its client holds back.
const plain = http.createServer(listener("request"));
await new Promise<void>((done) => plain.listen(0, "127.0.0.1", () => done()));
for (const expect of ["something-else", "100-continue"]) {
  const socket = net.connect((plain.address() as net.AddressInfo).port, "127.0.0.1");
  const answer = await new Promise<string>((done) => {
    const late = setTimeout(() => done("nothing before the body"), 5000);
    socket.once("data", (part) => { clearTimeout(late); done(String(part).split("\r\n")[0]); });
    socket.write(`POST / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: other\r\nExpect: ${expect}\r\nContent-Length: 3\r\n\r\n`);
  });
  console.log("upgrade without a listener", expect, "|", answer);
  socket.destroy();
}
plain.close();
