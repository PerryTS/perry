// Reads from receivers of no known type: the members of Fetch objects, their
// own properties, names nobody has, and the same of a subclass.
class Sub extends Request {
  get headers(): Headers { return super.headers; }
}
const make: Record<string, () => any> = {
  request: () => new Request("http://a.test/p?q=1", { method: "POST", body: "text", headers: { a: "1" } }),
  subclass: () => new Sub("http://a.test/s", { headers: { a: "2" } }),
  response: () => new Response("text", { status: 201, statusText: "made", headers: { a: "3" } }),
  blob: () => new Blob(["text"], { type: "text/plain" }),
  file: () => new File(["text"], "f.txt", { type: "text/plain", lastModified: 5 }),
  form: () => { const f = new FormData(); f.append("k", "v"); return f; },
  headers: () => new Headers({ a: "4" }),
};
const names = [
  "url", "method", "headers", "status", "statusText", "ok", "redirected", "mode", "credentials",
  "cache", "redirect", "integrity", "keepalive", "referrer", "duplex", "size", "type", "name", "lastModified",
  "get", "append", "clone", "text", "stream", "destroyed", "socket", "statusCode", "encoding", "write", "missing",
];
const show = (v: any): string => {
  if (v instanceof Headers) return "Headers a=" + v.get("a");
  if (typeof v === "function" || (typeof v === "object" && v !== null)) return typeof v;
  return JSON.stringify(v) ?? "undefined";
};
for (const [kind, create] of Object.entries(make)) {
  const o = create();
  console.log(kind, names.map((n) => n + "=" + show(o[n])).join(" "));
  console.log(kind, "same headers:", o.headers === o.headers, o.headers?.get("a"));
  o.extra = 1;
  Object.defineProperty(o, "status", { value: "own", configurable: true });
  console.log(kind, "own:", o.extra, o.status, delete o.extra, o.extra);
}

// An own accessor runs once per read, and one without a getter hides the member.
const get = (o: any, name: string) => o[name];
for (const [kind, create] of Object.entries(make)) {
  const o = create();
  let runs = 0;
  Object.defineProperty(o, "url", { configurable: true, get() { runs++; return "accessor"; } });
  Object.defineProperty(o, "type", { configurable: true, set() {} });
  console.log(kind, "accessor:", get(o, "url"), get(o, "url"), runs, get(o, "type"));
}
// Objects of other kinds under the same reads.
const others: any[] = [{ url: "plain", status: 1 }, [1, 2], "text", 7, new URL("http://a.test/x"), new Map([[1, 2]])];
console.log("others:", others.map((o) => ["url", "status", "size", "href", "length"].map((n) => show(o[n])).join("/")).join(" "));
