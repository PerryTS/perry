// A replaced global `fetch` returning a plain object (a test stub) or a
// `new Response(...)`: Response members on the awaited value use what the
// stub returned.
(globalThis as any).fetch = async (url: string) =>
  url === "/native"
    ? new Response(JSON.stringify({ id: "native" }), { status: 201 })
    : {
        ok: false,
        status: 418,
        statusText: "teapot",
        headers: { get: (k: string) => "h:" + k },
        json: async () => ({ id: "abc" }),
        text: async () => "body",
      };

async function main() {
  const r = await fetch("/x");
  console.log(typeof r.json, r.ok, r.status, r.statusText, r.headers.get("x"));
  console.log(JSON.stringify(await r.json()));
  console.log(await r.text());
  const n = await fetch("/native");
  console.log(n.status, n.ok, JSON.stringify(await n.json()));
}
main().catch((e) => console.log("ERR " + (e as Error).message));
