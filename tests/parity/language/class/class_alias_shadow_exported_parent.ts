// Local classes named like an imported class's exported (but not imported)
// parent, at module scope and inside a function.
import { Square } from "../../../fixtures/programs/_helpers/class_alias_shadow/shape.ts";

class Shape { local = true; area(): number { return -1; } }
function inner() { class Shape { deep = "yes"; } return new Shape(); }
const sq = new Square();
const sh = new Shape();
console.log(JSON.stringify(sq), JSON.stringify(sh), JSON.stringify(inner()));
console.log(Object.keys(sq).join(","), Object.keys(sh).join(","), Object.keys(inner()).join(","));
console.log(sq.area(), sh.area(), sq instanceof Shape, sh instanceof Shape);
