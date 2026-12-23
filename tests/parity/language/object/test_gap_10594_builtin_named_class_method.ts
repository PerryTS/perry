// A class that declares a method named like a Date builtin: every untyped call of
// that name in the module goes through class dispatch, for a Date and a plain
// object too, while a name no class declares keeps the guarded builtin.
function getTime(r: any) { return r.getTime(); }
function toISOString(r: any) { return r.toISOString(); }
class Stamp extends Date { getTime() { return super.getTime() + 1; } }
for (const r of [new Stamp(10), new Date(10), { getTime: () => "own", toISOString: () => "own" }]) {
  console.log(getTime(r), toISOString(r));
}
