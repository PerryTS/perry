// A charCodeAt walk over a large JSON.stringify result is linear.
// Every result here passes the 512 KiB large-output threshold. Without the
// header's encoding proof each charCodeAt rescanned the whole payload, so the
// walk was quadratic (json_pipeline never reached its final console.log).

function fnv(s: string): number {
  let h = 0x811c9dc5 | 0;
  for (let i = 0; i < s.length; i++) {
    h = Math.imul(h ^ s.charCodeAt(i), 0x01000193);
  }
  return h >>> 0;
}

function show(name: string, s: string): void {
  console.log(name, s.length, fnv(s).toString(16), s.charCodeAt(s.length - 2), s.charAt(s.length >> 1));
}

const records: any[] = [];
for (let i = 0; i < 40000; i++) {
  records.push({ id: i, name: "user" + i, tags: ["a", "b"], score: i * 0.5, active: i % 2 === 0 });
}
const unicode: any[] = [];
for (let i = 0; i < 30000; i++) {
  unicode.push({ id: i, city: "Zürich-" + i, mark: "✓😀" });
}
const nums: number[] = [];
for (let i = 0; i < 300000; i++) nums.push(i);
const big = "abcdefghij".repeat(200000);
const escaped = "abc\ndef\"hi".repeat(200000);

show("records", JSON.stringify(records));
show("unicode", JSON.stringify(unicode));
show("numbers", JSON.stringify(nums));
show("pretty", JSON.stringify(records, null, 2));
show("string", JSON.stringify(big));
show("escaped", JSON.stringify(escaped));
show("unicode-string", JSON.stringify("é😀x".repeat(200000)));
show("field", JSON.stringify({ text: big, n: 1 }));
show("fields", JSON.stringify({ id: 7, text: big, list: [1, 2, 3] }));
show("nested", JSON.stringify({ list: records }));
