// `export { Thing as Widget }` imported next to a local class named `Thing`.
import { Widget } from "../../../fixtures/programs/_helpers/class_alias_shadow/reexport.ts";

class Thing { own = 1; name(x = "l"): string { return "local.Thing:" + x; } }
const w = new Widget();
const t = new Thing();
console.log(JSON.stringify(w), JSON.stringify(t));
console.log(Object.keys(w).join(","), Object.keys(t).join(","));
console.log(w.name(), t.name(), w instanceof Widget, t instanceof Widget, w.constructor.name, t.constructor.name);
