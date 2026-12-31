import * as http2 from "node:http2";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

// `sendDate` says whether a response without a date gets one.
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "h2-"));
const file = path.join(dir, "f");
fs.writeFileSync(file, "text");
const fd = fs.openSync(file, "r");
const answers: Record<string, (s: any, headers: any, options: any) => void> = {
  respond: (s, headers, options) => {
    s.respond(headers, options);
    s.end("text");
  },
  file: (s, headers, options) => s.respondWithFile(file, headers, options),
  fd: (s, headers, options) => s.respondWithFD(fd, headers, { ...options, offset: 0 }),
  checked: (s, headers, options) =>
    s.respondWithFile(file, headers, { ...options, statCheck: () => {} }),
  "date taken away": (s, headers, options) =>
    s.respondWithFile(file, headers, {
      ...options,
      statCheck(_: any, all: any) {
        delete all.date;
      },
    }),
};
let answer = (_: any) => {};
let answered: any;
const server = http2.createServer();
server.on("stream", (stream: any) => {
  answered = stream;
  answer(stream);
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
for (const name of Object.keys(answers)) {
  for (const sendDate of [undefined, null, true, false, 0]) {
    for (const headers of [{}, { date: "own" }]) {
      answer = (stream) => answers[name](stream, headers, { sendDate });
      console.log(name, sendDate, JSON.stringify(headers));
      await new Promise<void>((resolve) => {
        const request: any = client.request();
        let body = "";
        request.on("response", (h: any) =>
          console.log("  date", h.date === "own" ? "own" : h.date !== undefined),
        );
        request.on("data", (data: any) => (body += data));
        request.on("close", () => {
          console.log("  body", body, "date" in answered.sentHeaders);
          resolve();
        });
      });
    }
  }
}
client.close();
server.close();
fs.closeSync(fd);
fs.rmSync(dir, { recursive: true });
