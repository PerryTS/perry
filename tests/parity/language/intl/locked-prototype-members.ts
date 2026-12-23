// U8LOCK2: the Intl service prototypes are locked built-in holders (DEC 250).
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
probe("Intl.PluralRules.prototype", Intl.PluralRules.prototype, "select", () => new Intl.PluralRules("en").select(1));
probe("Intl.ListFormat.prototype", Intl.ListFormat.prototype, "format", () => new Intl.ListFormat("en").format(["a", "b"]));
probe("Intl.Segmenter.prototype", Intl.Segmenter.prototype, "segment", () => typeof new Intl.Segmenter("en").segment("ab"));
probe("Intl.Locale.prototype", Intl.Locale.prototype, "maximize", () => new Intl.Locale("en").maximize().toString());
polyfill("Intl.PluralRules.prototype", Intl.PluralRules.prototype, "selectRange", typeof (Intl.PluralRules.prototype as any).selectRange === "function");
polyfill("Intl.DisplayNames.prototype", (Intl as any).DisplayNames.prototype, "of", false);
