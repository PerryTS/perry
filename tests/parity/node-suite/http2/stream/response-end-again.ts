import http2 from "node:http2";

// The callbacks of repeated `end()` calls of a compat response never run
// inside `end()`, and keep Node's order with the first one.
let events: string[] = [];
const log = (name: string) => () => events.push(name);
process.on("uncaughtException", (error: any) => events.push("caught " + error.message));

const cases: Record<string, (response: any) => void> = {
  "nothing to send": (response) => {
    response.end(log("first"));
    response.end(log("second"));
    response.end(log("third"));
  },
  data: (response) => {
    response.end("answered", log("first"));
    response.end(log("second"));
    response.end(log("third"));
  },
  "after a write": (response) => {
    response.write("answered");
    response.end(log("first"));
    response.end(log("second"));
  },
  throws: (response) => {
    response.end("answered");
    response.end(() => {
      throw new Error("second");
    });
  },
};

for (const name of Object.keys(cases)) {
  events = [];
  const server = http2.createServer((_request: any, response: any) => {
    response.on("finish", log("finish"));
    response.on("close", log("close"));
    cases[name](response);
    events.push("returned");
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  const request = client.request({ ":path": "/" });
  let text = "";
  request.on("data", (chunk) => (text += chunk));
  request.end();
  await new Promise((done) => setTimeout(done, 80));
  console.log(name, "|", text, "|", events.join(", "));
  client.destroy();
  server.close();
}
