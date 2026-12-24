// JSON.stringify serializes an Error as an ordinary object in every mode:
// its own enumerable properties, its toJSON, a replacer function or property
// list, indent, array elements and cycles (an Error cell keeps its own
// properties outside the plain-object layout).
const plain = new Error("plain");
const tagged: any = new Error("tagged");
tagged.code = "E_TAGGED";
tagged.n = 3;

console.log("bare element", JSON.stringify([plain]));
console.log("tagged element", JSON.stringify([tagged]));
console.log("mixed elements", JSON.stringify([1, tagged, "s", plain, null]));
console.log("nested", JSON.stringify({ a: [tagged], b: { c: tagged } }));
console.log("indent", JSON.stringify(tagged, null, 2));
console.log("indent elements", JSON.stringify([tagged, plain], null, "--"));
console.log("property list", JSON.stringify(tagged, ["message", "name", "code"]));
console.log("property list element", JSON.stringify([tagged], ["code"]));
console.log("property list indent", JSON.stringify({ e: tagged }, ["e", "n"], 1));

const seen: string[] = [];
const out = JSON.stringify({ e: tagged }, function (this: any, k, v) {
  seen.push(k + ":" + (this instanceof Error));
  return k === "n" ? undefined : v;
});
console.log("replacer function", out, seen.join(","));
console.log("replacer function indent", JSON.stringify([tagged], (k, v) => (k === "code" ? "X" : v), 1));

const own: any = new TypeError("own");
own.toJSON = function (this: any, key: string) {
  return "toJSON(" + key + ") " + this.message;
};
console.log("own toJSON", JSON.stringify(own), JSON.stringify([own]), JSON.stringify({ k: own }));
console.log("own toJSON indent", JSON.stringify({ k: own }, null, 1));
console.log("own toJSON list", JSON.stringify({ k: own }, ["k"]));
const keyed = { toJSON: (key: string) => "key=" + key };
console.log("toJSON key indent", JSON.stringify({ k: keyed, a: [keyed] }, null, 1));

class Coded extends Error {
  toJSON() {
    return { coded: this.message };
  }
}
console.log("inherited toJSON", JSON.stringify([new Coded("c")]));

const accessor: any = new Error("accessor");
Object.defineProperty(accessor, "lazy", { enumerable: true, get: () => 7 });
Object.defineProperty(accessor, "hidden", { enumerable: false, value: 1 });
console.log("accessor", JSON.stringify([accessor]), JSON.stringify(accessor, null, 1));

const cycle: any = new Error("cycle");
cycle.self = cycle;
for (const [label, run] of [
  ["cycle", () => JSON.stringify(cycle)],
  ["cycle element", () => JSON.stringify([cycle])],
  ["cycle indent", () => JSON.stringify(cycle, null, 1)],
] as const) {
  try {
    console.log(label, run());
  } catch (e: any) {
    console.log(label, e instanceof TypeError);
  }
}
