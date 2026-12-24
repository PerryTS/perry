// A client that ends its side of the connection together with its request:
// the request's handler runs, and what it answers at once reaches the client.
// An answer that comes later finds the connection closed, and its request
// aborted.
import http2 from "node:http2";
import net from "node:net";
import tls from "node:tls";
import { readFileSync } from "node:fs";

const fixture = (name: string) =>
  readFileSync(new URL("../../tls/fixtures/" + name, import.meta.url), "utf8");
const cert = fixture("localhost-cert.pem");
const key = fixture("localhost-key.pem");

const frame = (type: number, flags: number, id: number, body: Buffer) => {
  const head = Buffer.alloc(9);
  head.writeUIntBE(body.length, 0, 3);
  head[3] = type;
  head[4] = flags;
  head.writeUInt32BE(id, 5);
  return Buffer.concat([head, body]);
};
const literal = (index: number, value: string) =>
  Buffer.concat([Buffer.from([0x40 | index, value.length]), Buffer.from(value)]);
const HEADERS = 1;
const END_STREAM = 1;
const END_HEADERS = 4;
const END_STREAM_AND_HEADERS = 5;
const get = (id: number, path: string) =>
  frame(
    HEADERS,
    END_STREAM_AND_HEADERS,
    id,
    Buffer.concat([Buffer.from([0x82, 0x87]), literal(4, path), literal(1, "localhost")]),
  );
const post = (id: number, path: string, body: string) =>
  Buffer.concat([
    frame(
      HEADERS,
      END_HEADERS,
      id,
      Buffer.concat([Buffer.from([0x83, 0x87]), literal(4, path), literal(1, "localhost")]),
    ),
    frame(0, END_STREAM, id, Buffer.from(body)),
  ]);
const preface = Buffer.concat([
  Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"),
  frame(4, 0, 0, Buffer.alloc(0)),
]);

// The answer's text of every stream, from the frames the server sent.
const answers = (data: Buffer) => {
  const out: Record<string, string> = {};
  for (let at = 0; at + 9 <= data.length; ) {
    const length = data.readUIntBE(at, 3);
    if (data[at + 3] === 0) {
      const id = String(data.readUInt32BE(at + 5));
      out[id] = (out[id] ?? "") + data.subarray(at + 9, at + 9 + length).toString();
    }
    at += 9 + length;
  }
  return JSON.stringify(out);
};

for (const secure of [false, true]) {
  let seen: string[] = [];
  const answer = (req: any, res: any) => {
    const { url } = req;
    seen.push("request " + url);
    req.on("aborted", () => seen.push("aborted " + url));
    if (url === "/now") res.end("answer");
    if (url === "/echo") {
      let body = "";
      req.on("data", (chunk: Buffer) => { body += chunk; });
      req.on("end", () => res.end("got " + body));
    }
    if (url === "/late") setTimeout(() => res.end("late"), 100);
    if (url === "/parts") {
      res.write("first ");
      setTimeout(() => res.end("second"), 100);
    }
  };
  const server: any = secure
    ? http2.createSecureServer({ key, cert }, answer)
    : http2.createServer(answer);
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", () => resolve()));
  const port = server.address().port;

  const connection = (bytes: Buffer) =>
    new Promise<string>((resolve) => {
      const got: Buffer[] = [];
      const send = () => socket.end(bytes);
      const socket: any = secure
        ? tls.connect(
            { host: "127.0.0.1", port, servername: "localhost", ca: cert, ALPNProtocols: ["h2"] },
            send,
          )
        : net.connect(port, "127.0.0.1", send);
      socket.on("data", (chunk: Buffer) => got.push(chunk));
      socket.on("error", (error: any) => resolve("error " + error.code));
      socket.on("close", () => resolve(answers(Buffer.concat(got))));
    });

  console.log(secure ? "secure" : "plain");
  for (const paths of [["/now"], ["/late"], ["/parts"], ["/now", "/late", "/now"], ["/echo"], []]) {
    seen = [];
    const requests = paths.map((path, i) =>
      path === "/echo" ? post(2 * i + 1, path, "text") : get(2 * i + 1, path),
    );
    const body = await connection(Buffer.concat([preface, ...requests]));
    await new Promise((resolve) => setTimeout(resolve, 150));
    console.log(paths.join(" ") || "no request", "->", body, "|", seen.join(", "));
  }

  let complete = 0;
  for (let i = 0; i < 50; i++) {
    if ((await connection(Buffer.concat([preface, get(1, "/now")]))) === '{"1":"answer"}') complete++;
  }
  console.log("answered", complete, "of 50");
  complete = 0;
  for (let i = 0; i < 50; i++) {
    if ((await connection(Buffer.concat([preface, post(1, "/echo", "x")]))) === '{"1":"got x"}') complete++;
  }
  console.log("echoed", complete, "of 50");
  await new Promise<void>((resolve) => server.close(() => resolve()));
}
