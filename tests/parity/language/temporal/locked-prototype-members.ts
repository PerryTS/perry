// U8LOCK2: the Temporal prototypes are locked built-in holders (DEC 250).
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
probe("Temporal.PlainDate.prototype", Temporal.PlainDate.prototype, "add", () => new Temporal.PlainDate(2020, 1, 1).add({ days: 1 }).toString());
probe("Temporal.Duration.prototype", Temporal.Duration.prototype, "negated", () => new Temporal.Duration(1).negated().toString());
probe("Temporal.ZonedDateTime.prototype", Temporal.ZonedDateTime.prototype, "toString", () => new Temporal.ZonedDateTime(0n, "UTC").toString());
probe("Temporal.Instant.prototype", Temporal.Instant.prototype, "equals", () => Temporal.Instant.fromEpochMilliseconds(0).equals(Temporal.Instant.fromEpochMilliseconds(0)));
polyfill("Temporal.PlainTime.prototype", Temporal.PlainTime.prototype, "round", typeof (Temporal.PlainTime.prototype as any).round === "function");
polyfill("Temporal.PlainTime.prototype", Temporal.PlainTime.prototype, "toString", false);
