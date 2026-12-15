// Two modules each define `class Point`; both are used together, next to a
// third local `Point`.
import { Point as P1 } from "../../../fixtures/programs/_helpers/class_alias_shadow/point1.ts";
import { Point as P2 } from "../../../fixtures/programs/_helpers/class_alias_shadow/point2.ts";

class Point { local = 0; describe(a = "x", b = "y"): string { return "local:" + a + b; } }
const all = [new P1(), new P2(), new Point(), new P2(), new P1()];
console.log(JSON.stringify(all));
for (const p of all) console.log(p.constructor.name, Object.keys(p).join(","), p.describe());
console.log(new P2().describe("q"), new Point().describe("m"));
console.log(all[0] instanceof P1, all[0] instanceof P2, all[1] instanceof P2, all[2] instanceof Point, all[2] instanceof P1);
