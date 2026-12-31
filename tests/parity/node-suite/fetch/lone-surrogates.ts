import * as http from "node:http";

// Text with half of a surrogate pair is a body of EF BF BD, never of its raw
// bytes, and bytes stay as they are.
const HALF = "a" + String.fromCharCode(0xd83d) + "b";
const hex = (bytes: ArrayBuffer) => Buffer.from(bytes).toString("hex");
const post = (body: BodyInit) => new Request("http://x/", { method: "POST", body });
console.log("response", hex(await new Response(HALF).arrayBuffer()));
console.log("request", hex(await post(HALF).arrayBuffer()));
console.log("blob", hex(await new Blob([HALF, "é"]).arrayBuffer()), new Blob([HALF]).size);
console.log("file", hex(await new File([HALF], "name").arrayBuffer()));
console.log("params", await new Response(new URLSearchParams({ a: HALF })).text());
console.log("url", new URL("http://x/" + HALF + "?q=" + HALF).href);
const form = new FormData();
form.append("k", HALF);
const encoded = hex(await new Response(form).arrayBuffer());
console.log("form", encoded.includes("61efbfbd62"), encoded.includes("eda0bd"));
const bytes = Buffer.from("61eda0bd62", "hex");
console.log("bytes", hex(await new Response(bytes).arrayBuffer()), hex(await post(bytes).arrayBuffer()));

const server = http.createServer(async (request, response) => {
  const parts: Buffer[] = [];
  for await (const part of request) parts.push(part);
  response.end(Buffer.concat(parts).toString("hex"));
});
await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
const { port } = server.address() as any;
console.log("sent", await (await fetch(`http://127.0.0.1:${port}/`, { method: "POST", body: HALF })).text());
server.closeAllConnections();
server.close();
