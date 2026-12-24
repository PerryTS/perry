// A charCodeAt walk over a large trim/split/regex result is linear.
// Without the header encoding proof each charCodeAt rescanned the whole
// payload, so every walk below was quadratic.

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

const big = "abcdefghij".repeat(100000);
const wide = "abcdéfghi😀".repeat(50000);
const words: string[] = [];
for (let i = 0; i < 100000; i++) words.push("w" + i);
const csv = words.join(",");

show("trim", ("  " + big + "\n").trim());
show("trimStart", ("\t" + big).trimStart());
show("split-piece", ("x;" + big + ";y").split(";")[1]);
show("split-join", big.split("e").join("E"));
show("csv-roundtrip", csv.split(",").join("|"));
show("wide-split-piece", ("x;" + wide).split(";")[1]);
show("regex-split-piece", ("x;" + big).split(/;/)[1]);
show("regex-match", (big.match(/b.*/) as RegExpMatchArray)[0]);
show("regex-exec", (/c.*/.exec(big) as RegExpExecArray)[0]);
show("regex-match-g-join", (big.match(/abc/g) as RegExpMatchArray).join(""));
show("wide-regex-match", (wide.match(/é.*/) as RegExpMatchArray)[0]);
