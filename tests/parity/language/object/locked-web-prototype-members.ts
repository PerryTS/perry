// The prototypes of FormData, Request, Response and WritableStream are locked
// (DEC 250): no call on their instances reads a replaced member. Those of Headers,
// URLSearchParams and ReadableStream are not (open-prototype-members.ts).
const out = (s: string) => console.log(s);
function attempt(label: string, f: () => void) {
  try { f(); out(label + ": ok"); } catch (e: any) { out(label + ": " + (e && e.name) + ": " + String(e && e.message)); }
}
// DEC 250 on one built-in prototype P: replace, redefine and delete of a member
// it was born with are refused; a new member is an ordinary add and is called.
function probe(name: string, P: any, member: string, call: () => any) {
  attempt(name + "." + member + " =", () => { P[member] = function () { return "mine"; }; });
  attempt(name + "." + member + " define", () => { Object.defineProperty(P, member, { value: 1 }); });
  attempt("delete " + name + "." + member, () => { if (!delete P[member]) throw new Error("delete false"); });
  out(name + "." + member + " still built-in: " + (typeof P[member] === "function" && P[member].name === member));
  attempt(name + " call", () => { out(String(call())); });
  P.u8lockAdded = function () { return "added " + name; };
  out(String(P.u8lockAdded()));
}
// A polyfill's shape: feature test, then assign only if the test fails.
function polyfill(name: string, P: any, member: string, works: boolean) {
  attempt("polyfill " + name + "." + member + (works ? " (test passes)" : " (test fails)"), () => {
    if (!works) P[member] = function () { return "polyfilled"; };
  });
}
probe("FormData.prototype", FormData.prototype, "has", () => new FormData().has("x"));
probe("Request.prototype", Request.prototype, "clone", () => new Request("http://a.test/").clone().url);
probe("Response.prototype", Response.prototype, "clone", () => typeof new Response("x").clone());
probe("WritableStream.prototype", WritableStream.prototype, "getWriter", () => typeof new WritableStream().getWriter());
polyfill("Headers.prototype", Headers.prototype, "getSetCookie", typeof (Headers.prototype as any).getSetCookie === "function");
polyfill("FormData.prototype", FormData.prototype, "has", false);
