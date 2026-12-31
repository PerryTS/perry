// Parsers that keep the rest of the text: `this.s = this.s.slice(n)`, with the
// reads that stand between two steps. Every rest is also compared with one cut
// from the whole text, and rests that are kept must not change.
const texts = [
  "key = value; ".repeat(80),
  "clé = välue — 界; ".repeat(60),
  "😀, a😀 b;  ".repeat(70),
  "\ud83d x\ude00; ".repeat(90),
  "short;",
  "",
];

class Reader {
  s: string;
  out = 0;
  constructor(s: string) {
    this.s = s;
  }
  note(n: number) {
    this.out = (this.out * 31 + n) | 0;
  }
  tokens() {
    while (this.s.length > 0) {
      const at = this.s.indexOf(";");
      const end = at < 0 ? this.s.length : at + 1;
      const token = this.s.slice(0, end);
      this.note(token.length + token.charCodeAt(0));
      this.note(this.s.startsWith("key") ? 1 : 2);
      this.note(this.s.endsWith("; ") ? 3 : 4);
      this.note(this.s.lastIndexOf("a"));
      this.note(this.s.includes("界") ? 5 : 6);
      this.s = this.s.substring(end).trimStart();
    }
    return this.out;
  }
  characters() {
    while (this.s) {
      if (this.s[0] === "a") this.note(1);
      if (this.s.charAt(1) === "=") this.note(2);
      if (this.s.slice(0, 3) === "key") this.note(3);
      this.note(this.s.codePointAt(0)! + this.s.at(-1)!.charCodeAt(0));
      this.s = this.s.substr(1);
    }
    return this.out;
  }
  words() {
    let m: RegExpExecArray | null;
    while ((m = /^\s*(\S+)/.exec(this.s))) {
      this.note(m[1].length + m[0].length);
      this.s = this.s.slice(m[0].length);
    }
    return this.out;
  }
}

function captured(text: string) {
  let s = text;
  const kept: string[] = [];
  const step = () => {
    s = s.slice(7);
  };
  while (s.length) {
    kept.push(s);
    step();
  }
  return kept.every((k, i) => k === text.slice((i) * 7)) + ":" + kept.length;
}

// A queue: text arrives at the end and leaves at the front.
function queue(text: string) {
  const q = { s: "" };
  let whole = "";
  let sum = 0;
  for (let i = 0; i < 300; i++) {
    const piece = i + text.slice(0, 40);
    q.s += piece;
    whole += piece;
    if (i % 3) {
      sum += q.s.charCodeAt(0);
      q.s = q.s.slice(11);
    }
  }
  return whole.endsWith(q.s) + ":" + sum + ":" + q.s.length;
}

function asKeyAndJson(text: string) {
  const o: any = { s: text };
  for (let i = 0; i < 6; i++) o.s = o.s.slice(1);
  const map = new Map([[o.s, 1]]);
  return [map.get(text.slice(6)), { [o.s]: 2 }[text.slice(6)], JSON.stringify(o).length, o.s < "m", o.s + "!" === text.slice(6) + "!"];
}

for (const text of texts) {
  console.log(new Reader(text).tokens(), new Reader(text).characters(), new Reader(text).words());
  console.log(captured(text), queue(text), ...asKeyAndJson(text));
}

// Large enough that a copy of the rest at each step would show as a timeout.
const long = new Reader("ab cd ".repeat(100_000));
console.log(long.characters());
let top = "abcdé ".repeat(100_000);
let steps = 0;
while (top.length) {
  if (top.startsWith("é")) steps++;
  top = top.trimStart().slice(1);
}
console.log(steps);
