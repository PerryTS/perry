// A character read between appends sees the string as it is at the read, and
// what it returned does not change with the next append.
let text = "";
const add = (part: string) => { text += part; };
const grow = () => { add("é"); return text.length - 1; };
const growObject: any = { valueOf: grow, toString() { add("w"); return "0"; } };
const code = (i: any) => text.charCodeAt(i);
const char = (i: any) => text[i];

let index = 0;
const next = () => { index += 2; };
const kept: unknown[] = [];
let sum = 0;
for (let i = 0; i < 300; i++) {
  add(i === 150 ? "ñ€" : "k" + i);
  next();
  sum += text.charCodeAt(i) + (text.codePointAt(index) ?? 0) + text.charCodeAt(text.length - 1);
  sum += text?.charCodeAt(i) + (text[i] === "k" ? 1 : 0);
  if (i % 40 === 0) kept.push(text.charAt(i), text.at(-1), text[index], text?.[i], text[text.length - 1]);
}
console.log(sum, kept);

// Node reads the string first, then the argument that appends to it.
console.log(text.charCodeAt(grow()), text.codePointAt(grow()), code(growObject));
console.log([text.charAt(grow()), text.at(grow()), text[grow()], char(growObject)]);
console.log(text.charCodeAt((add("z"), text.length - 1)), text.length);
let cursor = 0;
console.log(text.charCodeAt(cursor++), text[cursor++], text.at(-cursor), text.charAt(++cursor), cursor);
console.log(text.charCodeAt(1e6), text.codePointAt(1e6), [text.charAt(1e6)], text.at(1e6), text[1e6]);

function rope(parts: string[]) {
  let own = "";
  let seen = "";
  for (const part of parts) {
    own += part;
    seen += own.charCodeAt(0) + own[own.length - 1] + own.at(-1);
    own = own + own;
  }
  return seen + own.length;
}
console.log(rope(["ab", "cd", "ñ", "€", "ef"]));

// A getter added to String.prototype keeps the string an index missed in.
let held: any;
Object.defineProperty(String.prototype, "9999", {
  get(this: any) { held = this; return "none"; }, configurable: true,
});
const before = text.length;
console.log(text[9999]);
add("later");
console.log(held.length === before, String(held) === text.slice(0, before));
