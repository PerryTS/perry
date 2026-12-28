// A `Bun.serve` body whose stream closed before it was sent goes out whole or
// not at all: a chunk that has no bytes is an error for the `error` handler,
// never a shorter body that looks complete. Bun 1.4.2 sends the chunks before
// it with their Content-Length. Node has no Bun.serve, so the expected output
// is committed.
const bytes = (text: string) => new TextEncoder().encode(text);
const detached = bytes("gone");
structuredClone(detached.buffer, { transfer: [detached.buffer] });
const chunks: [string, any][] = [
  ["string", "two"],
  ["empty", ""],
  ["Buffer", Buffer.from("two")],
  ["Uint16Array", new Uint16Array([0x4141])],
  ["DataView", new DataView(bytes("two").buffer, 1)],
  ["ArrayBuffer", bytes("two").buffer],
  ["SharedArrayBuffer", new SharedArrayBuffer(2)],
  ["detached", detached],
  ["number", 5],
  ["null", null],
  ["undefined", undefined],
  ["object", { length: 1 }],
];
const body = (parts: any[]) =>
  new ReadableStream({
    start(c) {
      for (const part of parts) c.enqueue(part);
      c.close();
    },
  });
const options = {
  port: 0,
  fetch(request: Request) {
    const name = new URL(request.url).pathname.slice(1);
    if (name === "many") return new Response(body(new Array(1_000_010).fill("x")));
    const chunk = chunks.find((entry) => entry[0] === name)![1];
    return new Response(body([bytes("one"), chunk, "three"]));
  },
};
const handled: any = Bun.serve({
  ...options,
  error: (error: Error) => new Response(`handled ${error.name}: ${error.message}`, { status: 500 }),
} as any);
const plain: any = Bun.serve(options as any);
const get = async (server: any, name: string) => {
  const response = await fetch(`http://127.0.0.1:${server.port}/${name}`);
  return [response.status, await response.text()] as const;
};
for (const [name] of chunks) {
  const [status, text] = await get(handled, name);
  console.log(name, status, JSON.stringify(text));
}
console.log("no handler", ...(await get(plain, "number")));
console.log("many", (await get(plain, "many"))[1].length);
await handled.stop(true);
await plain.stop(true);
