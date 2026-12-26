// `s = s.substring(n)` and `s = s.substr(n)` on a local, read only through its
// length and characters, against the same loop that keeps every suffix.
const texts = ["abcdefghij", "a😀b😀c", "\ud83dx\ude00y", "é".repeat(9), "", "abc".repeat(40)];

function bySubstring(text: string) {
  let s = text;
  let seen = "";
  while (s.length > 0) {
    seen += s.charCodeAt(0) + "," + s.length + ";";
    s = s.substring(3);
  }
  return seen + s.length;
}

function bySubstr(text: string) {
  let s = text;
  let seen = "";
  while (s.length > 0) {
    seen += s.charCodeAt(1) + "," + s.length + ";";
    s = s.substr(1);
  }
  return seen + s.length;
}

function mixed(text: string) {
  let s = text;
  let seen = "";
  while (s.length > 0) {
    s = s.substring(1);
    s = s.substr(0);
    s = s.slice(2);
    seen += s.charCodeAt(0) + ";";
  }
  return seen;
}

// A negative start is the whole string for substring, the tail for substr.
function negative(text: string) {
  let a = text;
  let b = text;
  a = a.substring(-2);
  b = b.substr(-2);
  return a.length + "," + b.length + "," + b.charCodeAt(0);
}

function keptSuffixes(text: string) {
  const kept: string[] = [];
  let s = text;
  while (s.length > 0) {
    kept.push(s);
    s = s.substring(3);
  }
  return kept.map((k) => k.length + ":" + k.charCodeAt(0)).join();
}

for (const text of texts) {
  console.log(bySubstring(text), bySubstr(text), mixed(text), negative(text), keptSuffixes(text));
}

// Large enough that copying the rest each time would show as a timeout.
let long = "abcdef".repeat(200_000);
let steps = 0;
while (long.length) {
  long = long.substring(6);
  steps++;
}
console.log(steps);

const notAString = { length: 2, substring: (n: number) => ({ length: 0, n }) };
let other = notAString as any as string;
while (other.length) other = other.substring(1);
console.log((other as any).n);
