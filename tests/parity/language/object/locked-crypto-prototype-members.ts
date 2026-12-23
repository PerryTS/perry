// The prototypes of Crypto and SubtleCrypto are locked (DEC 250): no call on
// their instances reads a replaced member.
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
const C: any = Object.getPrototypeOf(crypto);
probe("Crypto.prototype", C, "randomUUID", () => crypto.randomUUID().length);
probe("SubtleCrypto.prototype", Object.getPrototypeOf(crypto.subtle), "digest", () => typeof crypto.subtle.digest("SHA-256", new Uint8Array(1)));
polyfill("Crypto.prototype", C, "randomUUID", typeof C.randomUUID === "function");
