import http from "node:http";

// A stream body with a chunk that is no Uint8Array fails the fetch: the server
// never gets a shorter body that looks complete. An async iterable's values are
// converted instead.
const whole: string[] = [];
const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (chunk) => (body += chunk));
  req.on("end", () => { whole.push(body); res.end("ok"); });
  req.on("error", () => {});
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const url = `http://127.0.0.1:${(server.address() as any).port}/`;
const bytes = (text: string) => new TextEncoder().encode(text);
const chunks: [string, any][] = [
  ["Uint8Array", bytes("two")],
  ["Buffer", Buffer.from("two")],
  ["string", "two"],
  ["number", 5],
  ["null", null],
  ["undefined", undefined],
  ["ArrayBuffer", bytes("two").buffer],
  ["DataView", new DataView(bytes("two").buffer)],
];
const stream = (chunk: any) => {
  const parts = [bytes("one"), chunk, bytes("three")];
  let next = 0;
  return new ReadableStream({
    pull(controller) {
      if (next < parts.length) controller.enqueue(parts[next++]);
      else controller.close();
    },
  });
};
async function* iterable(chunk: any) {
  yield bytes("one");
  yield chunk;
  yield bytes("three");
}
async function post(name: string, body: any) {
  let outcome: string;
  try {
    outcome = String((await fetch(url, { method: "POST", body, duplex: "half" } as any)).status);
  } catch (e: any) {
    outcome = `${e.name}: ${e.message}`;
  }
  await new Promise((done) => setTimeout(done, 10));
  console.log(name, "->", outcome, whole.splice(0));
}
for (const [name, chunk] of chunks) await post(`stream of ${name}`, stream(chunk));
for (const chunk of [bytes("two"), "two"]) await post(`iterable of ${typeof chunk}`, iterable(chunk));
for (const [name, chunk] of chunks) {
  try {
    console.log(`Response of ${name}`, await new Response(stream(chunk)).text());
  } catch (e: any) {
    console.log(`Response of ${name}`, `${e.name}: ${e.message}`);
  }
}
server.close();
server.closeAllConnections();
