import { point, pair } from "./fixtures/shared.ts";
import { holderA } from "./fixtures/importer_a.ts";
import { holderB } from "./fixtures/importer_b.ts";
const m = new Map<object, string>([[point, "p"]]);
const w = new WeakMap<object, number>([[pair, 7]]);
console.log(pair[0] === pair[1], holderA[0] === point, holderB[0] === point, holderB[1] === pair);
console.log(m.get(holderA[0]), w.get(holderB[1] as object));
point.push(3);
console.log(JSON.stringify(holderA), JSON.stringify(holderB));
