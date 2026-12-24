// R-IMPORT-CONST: which binding an import name means is ResolveExport's
// answer: renames, defaults, chains, `export *` with and without a conflict.
import fallback, { RENAMED, theDefault, passedOn, ARGS, LIMIT } from "./fixtures/import_const/barrel.ts";
import { LIMIT as own, ARGS as through, RENAMED as twice } from "./fixtures/import_const/barrel2.ts";
import direct, { live, setLive } from "./fixtures/import_const/keys.ts";
import { ONLY_LEFT, ONLY_RIGHT } from "./fixtures/import_const/conflict.ts";
import * as conflict from "./fixtures/import_const/conflict.ts";
import { SIDE } from "./fixtures/import_const/settled.ts";
import { SIDE as LEFT } from "./fixtures/import_const/left.ts";
import { CK } from "./fixtures/import_const/cjs.cjs";
import cjs from "./fixtures/import_const/cjs.cjs";
import { Holder } from "./fixtures/import_const/holder.ts";
import { SIDE as FIELD, SIDE as HIDDEN } from "./fixtures/import_const/right.ts";

const show = (label: string, v: unknown) => console.log(label, JSON.stringify(v));
show("barrel", [fallback, RENAMED, theDefault, passedOn, ARGS, LIMIT]);
show("barrel of barrel", [own, through, twice]);
show("default", direct);
show("conflict", [ONLY_LEFT, ONLY_RIGHT, "SIDE" in conflict, Object.keys(conflict)]);
show("explicit wins", [SIDE, LEFT]);

const readLive = () => live;
show("live", [live, readLive()]);
setLive("second");
show("live", [live, readLive()]);

show("cjs", [CK, cjs.CK]);

// The methods read names their own module imports, and this module binds the
// same names to other constants: a method body keeps its own meaning wherever
// the compiler moves it.
function inlined(): unknown {
  const h = new Holder();
  return [h.pick(), h.name() + FIELD, h.hiddenName() + HIDDEN];
}
show("inlined", inlined());
