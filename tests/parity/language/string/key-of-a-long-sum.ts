// A String sum of many texts whose result is used as a property key, and one
// that grows from itself in a loop (ECMA-262 13.15.3, 7.1.19).
const NAMES = ["na", "nb", "nc", "nd", "ne", "nf", "ng", "nh", "ni", "nj", "nk", "nl", "nm", "no", "np", "nq", "nr", "ns", "nt", "nu", "nv", "nw", "nx", "ny"];

// 1. A key of six names out of 24: the store reaches the property the literal names.
function path(ids: number[]): string {
  let k = "k_";
  for (const i of ids) k += "<" + NAMES[i] + ">";
  return k;
}
// A key that starts with a number: 24 * 24 texts, none with a known start.
function numbered(i: number, j: number): string {
  const first = `${NAMES.join("").length}<${NAMES[i]}>`;
  return first + `<${NAMES[j]}>`;
}
function half(n: number): number { return (n & 0xff) >> 1; }
const table: any = {};
table["k_<nx><nd><nj><no><ns><nv>"] = 5;
table["k_<ny><na><nb><nc><nx><nw>"] = 7;
table["k_<na>"] = 9;
table["other"] = 11;
console.log(half(table["k_<nx><nd><nj><no><ns><nv>"]), half(table["k_<ny><na><nb><nc><nx><nw>"]), half(table["k_<na>"]));
table[path([22, 3, 9, 13, 17, 20])] = "text";
table[path([23, 0, 1, 2, 22, 21])] = { deep: "object" };
table[path([0])] = 1.5;
console.log(table["k_<nx><nd><nj><no><ns><nv>"], typeof table["k_<nx><nd><nj><no><ns><nv>"]);
console.log(table["k_<ny><na><nb><nc><nx><nw>"].deep, table["k_<na>"], table["other"] + 1);
console.log(table["k_<nx><nd><nj><no><ns><nv>"] + 1, table["k_<nx><nd><nj><no><ns><nv>"].length);
console.log(Object.keys(table).join(" "));

const later: any = {};
later["48<nx><nd>"] = 5;
later["48<ny><na>"] = 7;
later["48<zz>"] = 9;
console.log(half(later["48<nx><nd>"]), half(later["48<ny><na>"]), half(later["48<zz>"]));
later[numbered(22, 3)] = "300";
later[numbered(23, 0)] = { deep: "object" };
console.log(later["48<nx><nd>"], half(later["48<nx><nd>"]), later["48<nx><nd>"] + 1);
console.log(later["48<ny><na>"].deep, typeof later["48<ny><na>"], later["48<zz>"] + 1);

// 2. Few names: each key is exactly its own.
const KINDS = ["pos", "nrm", "uvw"];
const getters: Record<string, number> = {};
for (let i = 0; i < KINDS.length; i++) getters["get_" + KINDS[i] + "_x"] = i + 1;
getters["get_pow_x"] = 100;
console.log(getters["get_pow_x"], getters["get_pos_x"], getters["get_nrm_x"], getters["get_uvw_x"]);

// 3. The text of a node inside the text of its parent.
class FlowNode {
  name: string;
  kids: FlowNode[] = [];
  constructor(i: number) { this.name = NAMES[i % NAMES.length]; }
}
function flowOf(node: FlowNode): string {
  let flow = "// code\n\n";
  for (const kid of node.kids) {
    const slotName = kid.name;
    if (slotName) {
      if (flow.length > 0) flow += "\n";
      flow += `\t// flow -> ${slotName}\n`;
    }
    flow += `${flowOf(kid)}\n\t`;
  }
  return flow;
}
const root = new FlowNode(0);
for (let i = 1; i < 40; i++) {
  const n = new FlowNode(i);
  for (let j = 0; j < 3; j++) n.kids.push(new FlowNode(i * 7 + j));
  root.kids.push(n);
}
const text = flowOf(root);
console.log(text.length, text.slice(0, 40), JSON.stringify(text.slice(-30)));
