// The text of `Response.json` and of a body, header or URL made from a string,
// whichever way the string was made.
const chinese = "\u4e2d\u6b63\u8def";
const bodies: Record<string, unknown> = {
  short: { a: 1 },
  wide: { chinese },
  "wide last": "a".repeat(5_000) + chinese,
  "100 KB": Array.from({ length: 1_500 }, (_, i) => ({ i, name: chinese + i, tail: "x".repeat(30) })),
  "1 MB": (chinese + "abc").repeat(90_000),
  "half a pair": JSON.parse('"a\\ud800b"'),
  toJSON: { toJSON: () => ({ made: chinese }) },
};
const sum = (bytes: Uint8Array) => {
  let h = 0;
  for (let i = 0; i < bytes.length; i++) h = (Math.imul(h, 31) + bytes[i]) | 0;
  return h;
};
async function show(name: string, response: Response) {
  const bytes = new Uint8Array(await response.clone().arrayBuffer());
  const text = await response.text();
  console.log(name, response.status, response.headers.get("content-type"), bytes.length, sum(bytes), text.length, text.slice(0, 24));
}
for (const [name, value] of Object.entries(bodies)) {
  const text = JSON.stringify(value);
  await show(name, Response.json(value));
  await show(name + ", made", Response.json(value, { status: 201, headers: { "x-a": "b" } }));
  await show(name + ", string", new Response(text));
  // The same text as a slice, a sum of parts and a decoded one.
  await show(name + ", slice", new Response(("\u8def" + text).slice(1)));
  await show(name + ", parts", new Response(text.slice(0, 7) + text.slice(7)));
  await show(name + ", decoded", new Response(Buffer.from(text).toString()));
  const request = new Request("http://a.test/", { method: "POST", body: text });
  console.log(name, "request", (await request.text()) === text);
}
for (const bad of [undefined, () => 1, 1n, { get a() { throw new RangeError("getter"); } }]) {
  try {
    Response.json(bad);
    console.log("no error");
  } catch (error) {
    console.log((error as Error).name);
  }
}
console.log(new Headers({ "x-l": "caf\u00e9" }).get("x-l"), new Headers([["x-t", "a\tb"]]).get("X-T"));
