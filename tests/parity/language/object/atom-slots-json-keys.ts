// SEEDLINK S1: JSON.parse with thousands of distinct keys interns run-time
// atoms past the slot image's capacity; lookups by literal and by computed
// spelling meet the same keys, before and after more garbage.
const M = 6000;
let text = "{";
for (let i = 0; i < M; i++) text += (i ? "," : "") + JSON.stringify("jk_" + i.toString(36)) + ":" + i;
text += "}";
const parsed = JSON.parse(text);
let total = 0;
for (const k of Object.keys(parsed)) total += parsed[k];
console.log("parsed", Object.keys(parsed).length, total, parsed.jk_0, parsed["jk_" + (M - 1).toString(36)]);
for (let r = 0; r < 20; r++) {
    const junk: string[] = [];
    for (let j = 0; j < 2000; j++) junk.push("x" + j + r);
}
const nested = JSON.parse(JSON.stringify({ list: [parsed, { jk_0: "again", length: 3 }] }));
console.log(nested.list[0].jk_1, nested.list[1].jk_0, nested.list[1].length, Object.keys(nested.list[0]).length);
const rows = JSON.parse("[" + Array.from({ length: 300 }, (_, i) => `{"row_${i}":${i},"id":${i}}`).join(",") + "]");
console.log(rows.length, rows[299].row_299, rows[5].id, Object.keys(rows[42]).join(","));
console.log(JSON.stringify(parsed).length === text.length);
