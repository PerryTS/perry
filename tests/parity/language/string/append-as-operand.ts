// `s += x` as an operand of `&&`, `||`, `??`, `?:`, `,` and `void`: the result
// is right whether or not something reads the value of the operand, and a value
// that was read is not changed by a later append.
const long = "0123456789abcdefghij";

function unused(n: number) {
  let s = "";
  for (let i = 0; i < n; i++) {
    i % 2 === 0 && (s += long);
    i % 3 === 0 || (s += "b" + i);
    (i % 5 === 0 ? null : i) ?? (s += "c");
    i % 7 === 0 ? (s += "d") : (s += "e");
    i, (s += "f");
    void (s += "g");
    i % 2 === 0 && (i % 4 === 0 ? void (s += "h") : (0, (s += "i")));
  }
  return s;
}
const all = unused(40);
let sum = 0;
for (let i = 0; i < all.length; i++) sum = (sum * 31 + all.charCodeAt(i)) % 1000003;
console.log(all.length, sum, all.slice(0, 60), all.slice(-30));

// Every value that is read stays as it was.
function used() {
  let s = long;
  const seen: any[] = [];
  seen.push(true && (s += "1"));
  s += "x";
  seen.push(false || (s += "2"));
  s += "x";
  seen.push(null ?? (s += "3"));
  s += "x";
  seen.push(s.length > 5 ? (s += "4") : 0);
  s += "x";
  seen.push((0, (s += "5")));
  s += "x";
  seen.push(void (s += "6"));
  s += "x";
  const last = (s.length, s.length > 5 && (s += "7"));
  s += "x";
  seen.push(last, s);
  return seen;
}
for (const value of used()) console.log(value);

// A closure's accumulator, as React's renderToString writes it.
function render(chunks: (string | null)[]) {
  let result = "";
  const stream = {
    push: function (chunk: string | null) {
      null !== chunk && (result += chunk);
      return !0;
    },
    returns: (chunk: string) => (result += chunk),
  };
  const kept: string[] = [];
  for (const chunk of chunks) {
    stream.push(chunk);
    if (chunk === null) kept.push(result);
    if (chunk === "keep") kept.push(stream.returns("!"));
  }
  return [result, ...kept];
}
const parts: (string | null)[] = [];
for (let i = 0; i < 30; i++) parts.push(i % 10 === 9 ? null : i % 10 === 5 ? "keep" : "<li>" + i + "</li>");
for (const text of render(parts)) console.log(text);

// The value of an assignment that nobody reads, for the other kinds of store.
function stores() {
  const list: number[] = [], bytes = new Uint8Array(4), object: any = {};
  let count = 0;
  for (let i = 0; i < 4; i++) {
    i > 0 && list.push(i);
    i > 1 ? (bytes[i] = 300 + i) : (list[9] = i);
    i || (object.first = i), void (object["k" + i] = i);
    void (i > 2 && (count += i), count++);
  }
  const read = [true && list.push(7), 1 ? (bytes[0] = 257) : 0, (0, (object.last = "z"))];
  return [list, Array.from(bytes), object, count, read];
}
console.log(JSON.stringify(stores()));

// The right side appends to the same string: the left side is read before it.
function inner(yes: boolean) {
  let s = long;
  const append = (text: string) => { s += "<" + text + ">"; return "r"; };
  const object: any = { toString() { s += "!"; return "o"; } };
  for (let i = 0; i < 3; i++) {
    yes && (s += "a");
    yes && (s += (s += "b"));
    yes && (s += append("c"));
    yes && (s += "d" + append("e") + "f");
    yes && (s += object);
    s += "g";
    s += append("h");
    s = s + "i" + append("j") + append("k");
  }
  return s;
}
console.log(inner(true));

// The closure that appends knows `s` for a string, this function does not.
function read(yes: boolean) {
  let s = long;
  s += "0";
  const append = () => { yes && (s += "x"); };
  append();
  const kept = s;
  append();
  return [kept, s];
}
console.log(read(true));
await 0;
export {};
