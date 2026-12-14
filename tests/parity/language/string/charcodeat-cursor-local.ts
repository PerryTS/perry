// A charCodeAt cursor that follows a local: a loop-body `const` rebound each
// iteration, an inlined helper's parameter copy, astral and BMP text, a
// backward scan, and collections while the cursor is live (R-CCA-CURSOR-LOCAL).
function width(s: string): number {
  let w = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    w += c >= 0xd800 && c <= 0xdbff ? 2 : c > 0x7f ? 1 : 0;
  }
  return w;
}

const words = ["plain", "café", "😀smile", "日本語", "", "x🎉yéz"];
for (let round = 0; round < 3; round++) {
  const out: string[] = [];
  for (let k = 0; k < words.length; k++) {
    const s = words[(k + round) % words.length] + (round ? "é" : "");
    let sum = 0;
    for (let i = 0; i < s.length; i++) sum = (sum * 31 + s.charCodeAt(i)) | 0;
    let back = 0;
    for (let i = s.length - 1; i >= 0; i--) back = (back * 7 + s.charCodeAt(i)) | 0;
    out.push(`${s.length}:${sum}:${back}:${width(s)}`);
  }
  console.log(out.join(" "));
}

// The same const name, a new string each iteration, read out of order.
let acc = 0;
for (let i = 0; i < 200; i++) {
  const t = (i % 2 ? "éè" : "ab") + i.toString(36) + "😀".repeat(i % 3);
  acc = (acc + t.charCodeAt(t.length - 1) + t.charCodeAt(0) * 3 + t.charCodeAt(1)) | 0;
  if (i % 50 === 0) {
    const junk: number[][] = [];
    for (let j = 0; j < 2000; j++) junk.push([j, j + 1]);
    acc = (acc + junk.length + t.charCodeAt(2)) | 0;
  }
}
console.log("acc", acc);

// A var rebound conditionally keeps its cursor while it holds one string.
function scan(n: number): number {
  let r = 0;
  for (let i = 0; i < n; i++) {
    if (i % 4 === 0) {
      var v = "über" + i + "😃";
    }
    r = (r + v!.charCodeAt(i % v!.length)) | 0;
  }
  return r;
}
console.log("scan", scan(40));
