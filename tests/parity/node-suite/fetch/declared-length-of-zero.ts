// A body with `content-length: 0`: a method without a payload sends it chunked, and the framing
// of an empty body depends on the method. The others refuse a body that is not empty.
import net from "node:net";
const server = net.createServer((socket) => {
  let text = "";
  socket.on("data", (chunk) => {
    text += chunk.toString("latin1");
    const end = text.indexOf("\r\n\r\n");
    if (end < 0 || (/transfer-encoding: chunked/i.test(text) && !text.endsWith("\r\n0\r\n\r\n"))) return;
    const lines = text.slice(0, end).split("\r\n");
    console.log("  sent", lines[0], lines.filter((l) => /^(content-length|transfer-encoding):/i.test(l)).join(), JSON.stringify(text.slice(end + 4)));
    socket.end("HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok");
  });
});
await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const url = `http://127.0.0.1:${(server.address() as net.AddressInfo).port}/`;
const stream = () => new ReadableStream({ start(c) { c.enqueue(new TextEncoder().encode("hello")); c.close(); } });
const run = async (method: string, length: string | undefined, kind: string, body: any): Promise<void> => {
  const headers: any = length === undefined ? {} : { "content-length": length };
  try {
    const r = await fetch(url, { method, headers, body, duplex: "half" } as any);
    console.log(method, length, kind, r.status, await r.text());
  } catch (e: any) { console.log(method, length, kind, e.message, e.cause?.name, e.cause?.code); }
};
for (const method of ["DELETE", "OPTIONS", "REPORT"]) {
  await run(method, "0", "string", "hello");
  await run(method, "00", "stream", stream());
  await run(method, "0", "bytes", new Uint8Array([104, 105]));
}
for (const method of ["DELETE", "REPORT", "POST", "PATCH", "QUERY", "PROPFIND"]) {
  await run(method, "0", "empty string", "");
  await run(method, "0", "no body", undefined);
  await run(method, undefined, "no body", undefined);
}
for (const method of ["POST", "PUT", "PATCH", "QUERY", "PROPPATCH"]) await run(method, "0", "stream", stream());
await run("DELETE", "9", "stream", stream());
server.close();
