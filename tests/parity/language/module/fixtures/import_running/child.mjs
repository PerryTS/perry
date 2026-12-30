import { note } from "./note.mjs";
export const seen = "child";
import("./parent.mjs").then((m) => {
  note("parent", Object.keys(m).join(), m.x, m.leafValue, m.leaf.leafValue, new m.Renamed().v, m.Leaf === m.Renamed);
});
