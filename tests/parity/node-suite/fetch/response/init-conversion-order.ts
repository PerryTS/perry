// WebIDL converts the body before it reads the init, for every shape of init.
const log: string[] = [];
const body = (name = "body") => ({ toString() { log.push(name); return name; } }) as any;
const text = { toString() { log.push("text"); return "ok"; } } as any;
const flush = (label: string, response: Response) => {
  console.log(label, log.splice(0).join(), response.status, response.statusText, response.headers.get("content-type"));
  return response;
};

const getters: any = {
  get status() { log.push("status"); return 201; },
  get statusText() { log.push("statusText"); return "made"; },
  get headers() { log.push("headers"); return { "x-a": "1" }; },
};
const order = () => log.splice(0).map((entry) => (entry === "body" ? entry : "init")).filter((e, i, all) => e !== all[i - 1]).join();

let response = new Response(body(), getters);
console.log("variable", order(), response.status, response.statusText, await response.text());
response = Reflect.construct(Response, [body(), getters]);
console.log("reflect", order(), response.status, await response.text());
class Sub extends Response {}
response = new Sub(body(), getters);
console.log("subclass", order(), response.status, await response.text());
console.log("literal", await flush("literal", new Response(body(), { statusText: text })).text());
const dynamic: any = { statusText: text };
console.log("dynamic", await flush("dynamic", new Response(body(), dynamic)).text());

// A Response the init builds keeps its own body, and so does the outer one.
let inner: Response | undefined;
const nested: any = { get headers() { inner = new Response(new Blob(["inner"], { type: "in/ner" })); return {}; } };
response = new Response(new Blob(["outer"], { type: "out/er" }), nested);
console.log("nested", await response.text(), response.headers.get("content-type"), await inner!.text(), inner!.headers.get("content-type"));

// A body that throws stops the construction before the init is read.
try {
  new Response({ toString() { throw new Error("no body"); } } as any, getters);
} catch (error) {
  console.log("throws", (error as Error).message, JSON.stringify(order()));
}
// An init that throws leaves nothing for the next Response.
try {
  new Response("left over", { get status() { throw new Error("no init"); } } as any);
} catch (error) {
  console.log("init throws", (error as Error).message);
}
response = new Response();
console.log("next", response.body, response.headers.get("content-type"));

// The init may write to a byte body: its bytes are copied afterwards.
const bytes = new Uint8Array([97, 98]);
response = new Response(bytes, { get status() { bytes[0] = 122; return 200; } } as any);
console.log("bytes", await response.text());
const params = new URLSearchParams("a=1");
response = new Response(params, { get status() { params.append("b", "2"); return 200; } } as any);
console.log("params", await response.text());
