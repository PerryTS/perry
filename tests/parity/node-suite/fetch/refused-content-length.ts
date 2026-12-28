// fetch refuses a content-length that is not a number, or that is not the length of the body.
import http from "node:http";
const srv = http.createServer((q, r) => { q.resume(); q.on("end", () => r.end("ok")); });
await new Promise<void>((r) => srv.listen(0, "127.0.0.1", r));
const url = "http://127.0.0.1:" + (srv.address() as any).port + "/";
const bodies: [string, () => any][] = [
  ["no body", () => undefined], ["null", () => null], ["empty string", () => ""], ["empty bytes", () => new Uint8Array(0)],
  ["empty stream", () => new ReadableStream({ start(c) { c.close(); } })], ["string", () => "abc"], ["bytes", () => new Uint8Array(3)],
  ["stream", () => new ReadableStream({ start(c) { c.enqueue(new Uint8Array(3)); c.close(); } })],
];
for (const [kind, body] of bodies) for (const length of ["3", "03", "5", "3x", "3.0", "+3", "-3", "3, 3", "", "99999999999999999999"]) {
  const name = `${kind}, content-length ${JSON.stringify(length)}`;
  try { const r = await fetch(url, { method: "POST", headers: { "content-length": length }, body: body(), duplex: "half" } as any); console.log(name, "|", r.status, await r.text()); }
  catch (e: any) { console.log(name, "|", e.message, "|", e.cause?.name, e.cause?.code, e.cause?.message); }
}
srv.close(); srv.closeAllConnections();
