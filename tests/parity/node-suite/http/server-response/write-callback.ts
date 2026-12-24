// The callback of `write()` runs once the socket took the chunk: a handler that
// waits for it to go on, or to end, is not stuck.
import http from "node:http";

const log: string[] = [];
const cases: Record<string, (response: any) => void> = {
  "ends in it": (r) => (r.write("a", () => r.end("z")), log.push("sync")),
  chain: (r) =>
    r.write("a", () => {
      log.push("1");
      r.write("b", () => {
        log.push("2");
        r.end("c", () => log.push("3"));
      });
    }),
  order: (r) => {
    r.write("a", () => log.push("a"));
    r.write("b", () => log.push("b"));
    r.on("finish", () => log.push("finish"));
    r.on("close", () => log.push("close"));
    r.end("c", () => log.push("end"));
  },
  late: (r) => {
    r.write("a", (error: any) => log.push(`written ${error}`));
    setTimeout(() => (log.push("timer"), r.end()), 30);
  },
  sized: (r) => (r.setHeader("Content-Length", 2), r.write("a", () => r.end("z"))),
  HEAD: (r) => r.write("a", () => (log.push("written"), r.end("z"))),
  "no content": (r) => ((r.statusCode = 204), r.write("a", () => (log.push("written"), r.end()))),
  "empty chunk": (r) => r.write("", () => (log.push("written"), r.end("z"))),
  buffer: (r) => r.write(Buffer.from("abc"), "utf8", () => (log.push("written"), r.end("z"))),
  corked: (r) => {
    r.cork();
    r.write("a", () => (log.push("written"), r.end("z")));
    setTimeout(() => (log.push("uncork"), r.uncork()), 20);
  },
  flushed: (r) => (r.flushHeaders(), r.write("a", () => (log.push("written"), r.end("z")))),
  destroyed: (r) => (r.write("a", (error: any) => log.push(`written ${error?.code}`)), r.destroy()),
  "after destroy": (r) => (r.destroy(), log.push(String(r.write("a", (error: any) => log.push(`written ${error?.code}`))))),
  many: (r) => {
    let left = 20;
    const next = () => (left-- > 0 ? r.write("x".repeat(20000), next) : r.end());
    next();
  },
  throws: (r) => {
    r.write("a", () => {
      throw new Error("mine");
    });
    setTimeout(() => r.end("z"), 20);
  },
};
process.on("uncaughtException", (error) => log.push(`uncaught ${error.message}`));
const server = http.createServer((q, r) => cases[decodeURIComponent(q.url!.slice(1))]!(r));
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
for (const name of Object.keys(cases)) {
  log.length = 0;
  const method = name === "HEAD" ? "HEAD" : "GET";
  const answer = await new Promise<string>((done) => {
    const options = { port, host: "127.0.0.1", agent: false as const, method, path: `/${encodeURIComponent(name)}` };
    const request = http.request(options, (response) => {
      let text = "";
      response.on("data", (chunk) => (text += chunk));
      response.on("end", () => done(text.length > 20 ? `${text.length} characters` : JSON.stringify(text)));
      response.on("error", (error: any) => done(`error ${error.code}`));
    });
    request.on("error", (error: any) => done(`error ${error.code}`));
    request.end();
  });
  await new Promise((done) => setTimeout(done, 40));
  console.log(name, answer, log.join(", "));
}
server.close();
