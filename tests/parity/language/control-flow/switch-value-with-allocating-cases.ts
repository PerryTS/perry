// The value of a switch is read once and compared with every case expression.
let kept: unknown[] = [];
const pad = "p".repeat(60);
function made(text: string): string {
  const rows: object[] = [];
  for (let k = 0; k < 1500; k++) rows.push({ k, s: "x" + k });
  kept = rows;
  return text + pad;
}

const holder: { s: string; list: string[] } = { s: "", list: [""] };
const read = (h: { s: string }) => h.s;

function property(i: number): string {
  switch (holder.s) {
    case made("a" + i): return "first";
    case made("v" + i): return "second";
    case made("b" + i): return "third";
  }
  return "none";
}
function element(i: number): string {
  switch (holder.list[0]) {
    case "x": return "literal";
    case made("a" + i): return "first";
    default: return "default";
    case made("v" + i): return "second";
  }
}
function result(i: number): string {
  let out = "";
  switch (read(holder)) {
    case made("a" + i): out += "first ";
    case made("v" + i): out += "second ";
    case made("b" + i): out += "third"; break;
    default: out += "default";
  }
  return out;
}

const counts = new Map<string, number>();
for (let i = 0; i < 1500; i++) {
  holder.s = holder.list[0] = "v" + i + pad;
  for (const got of ["property " + property(i), "element " + element(i), "result " + result(i)]) {
    counts.set(got, (counts.get(got) ?? 0) + 1);
  }
}
for (const [got, count] of counts) console.log(got, count);
console.log(kept.length);
