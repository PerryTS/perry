// sizes: 200 1200
// operation: one text of 1000 characters scanned three ways
// Text outside latin1: index, slice, trim and code points.
const N = Number(process.argv[2] ?? 1);
const text = "  h\u00e9llo w\u00f6rld \u65e5\u672c\u8a9e \u{1f600} end ".repeat(40);
let sum = 0;
for (let r = 0; r < N; r++) {
  for (let i = 0; i < text.length; i++) sum += text.charCodeAt(i);
  for (const ch of text) sum += ch.length;
  for (let i = 0; i + 10 < text.length; i += 10) sum += text.slice(i, i + 10).trim().length;
}
console.log(sum);
