// Uint8Array.prototype's own members are locked (DEC 250): a replaced member is
// a TypeError, never a store the by-name call ignores. %TypedArray%.prototype is
// not locked (replaced-proto-member-kinds.ts).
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
probe("Uint8Array.prototype", Uint8Array.prototype, "toBase64", () => (new Uint8Array([251, 255]) as any).toBase64());
probe("Uint8Array.prototype", Uint8Array.prototype, "setFromHex", () => JSON.stringify((new Uint8Array(2) as any).setFromHex("abcd")));
out(String((Buffer.from([9]) as any).toHex()));
polyfill("Uint8Array.prototype", Uint8Array.prototype, "toHex", false);
// An own member of one instance still shadows the prototype's.
const own: any = new Uint8Array(1);
own.toHex = function () { return "own"; };
out(own.toHex() + " " + (new Uint8Array([1]) as any).toHex());
