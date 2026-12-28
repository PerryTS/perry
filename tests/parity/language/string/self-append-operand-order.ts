// `s = s + a + b` in a loop: each `+` converts its operand, with the default
// hint, before the next operand is evaluated. The loops take their count from an
// argument, because a short loop of a known length is unrolled.
const log: string[] = [];
const both = (name: string): any => ({
  valueOf: () => (log.push(`${name}.valueOf`), `${name}V`),
  toString: () => (log.push(`${name}.toString`), `${name}S`),
});
const next = (name: string): any => (log.push(`eval ${name}`), both(name));
const show = (label: string, value: unknown): void => console.log(label, value, log.splice(0).join(" "));

function objects(rounds: number): string {
  let s = "<";
  for (let i = 0; i < rounds; i++) s = s + "[" + next("a") + next("b") + "]";
  return s;
}
show("objects", objects(2));

function noLiteral(rounds: number): string {
  let s = "<";
  for (let i = 0; i < rounds; i++) s = s + next("a") + next("b");
  return s;
}
show("no literal", noLiteral(2));

function compound(rounds: number): string {
  let s = "<";
  for (let i = 0; i < rounds; i++) s += next("a") + next("b");
  return s;
}
show("compound", compound(2));

function changes(rounds: number): string {
  let s = "<";
  const o: any = { v: 1, valueOf() { return this.v; } };
  for (let i = 0; i < rounds; i++) s = s + "." + o + (o.v++, ",") + o;
  return s;
}
show("changes", changes(2));

function mixed(a: any, b: any, rounds = Number("2")): string {
  let s = "<";
  for (let i = 0; i < rounds; i++) s = s + "." + a + b;
  return s;
}
show("primitives", mixed(null, undefined) + mixed(true, 10n) + mixed([1, 2], {}) + mixed(-0, 1.5));
show("hint", mixed({ [Symbol.toPrimitive]: (hint: string) => hint }, "日"));
let shared: any = "before";
const writes: any = { valueOf: () => ((shared = "after"), "V") };
function observed(rounds: number): string {
  let s = "<";
  for (let i = 0; i < rounds; i++) s = s + writes + shared;
  return s;
}
show("observed", observed(2));

// `last` is a module binding, so each operand is converted before it is read.
let last: any = "|";
function beforeRead(a: any, b: any, rounds = Number("2")): string {
  let s = "<";
  for (let i = 0; i < rounds; i++) s = s + a + b + last;
  return s;
}
function fromEmpty(a: any, b: any, rounds = Number("2")): string {
  let s = "";
  for (let i = 0; i < rounds; i++) s = s + a + b;
  return s;
}
class Labelled { static toString() { return "text of the class"; } }
class Counted { static valueOf() { return 7; } }
for (const append of [mixed, beforeRead, fromEmpty]) {
  show(`${append.name} objects`, append(both("a"), both("b")));
  show(`${append.name} classes`, append(Labelled, Counted));
  show(`${append.name} built in`, append(new Date(NaN), /x/g));
  show(`${append.name} primitives`, append(null, true) + append(undefined, 10n));
  for (const pair of [[Symbol("x"), "b"], [both("a"), Symbol("x")], [Symbol("x"), both("b")]]) {
    try {
      show(`${append.name} symbol`, append(pair[0], pair[1]));
    } catch (e) {
      show(`${append.name} symbol`, (e as Error).name);
    }
  }
}

// The left side is not a string yet: it is converted after the next operand is
// evaluated.
function left(values: any[]): string {
  let s: any = "";
  let out = "";
  for (const value of values) {
    s = value;
    s = s + "." + next("b");
    out += s + ";";
    s = value;
    s = s + String(next("text")) + next("b");
    out += s + ";";
  }
  return out;
}
show("left", left([both("s"), 1, null, "text"]));
try {
  show("left symbol", left([Symbol("s")]));
} catch (e) {
  show("left symbol", (e as Error).name);
}
function leftGrows(rounds: number): string {
  let s: any = "";
  let out = "";
  const o: any = {
    valueOf() {
      for (let i = 0; i < once; i++) s = s + "x" + "y";
      return "V";
    },
  };
  for (let i = 0; i < rounds; i++) {
    s = both("s");
    s = s + "." + o + ";" + o;
    out += s + "\n";
  }
  return out;
}

// The conversion appends to the string on the left, which the `+` has read
// already. It does so in a loop, where an append grows a string in place.
const once = Number("1");
let grown = "<";
let comma = ",";
const grows: any = {
  valueOf() {
    for (let i = 0; i < once; i++) grown = grown + "x" + "y";
    return "V";
  },
};
for (let i = 0; i < Number("6"); i++) grown = grown + "." + grows + "-" + grows;
console.log(grown);
grown = "<";
for (let i = 0; i < Number("6"); i++) grown = grown + "." + grows + comma;
console.log(grown);

function captured(rounds: number): string {
  let s = "<";
  const o: any = {
    valueOf() {
      for (let i = 0; i < once; i++) s = s + "x" + "y";
      return "V";
    },
  };
  for (let i = 0; i < rounds; i++) s = s + "." + o + "-" + o;
  for (let i = 0; i < rounds; i++) s = s + "." + o + comma;
  return s;
}
console.log(captured(6));

show("left grows", leftGrows(3));

// The left side is an object that converts to a string on the heap, and the
// conversion of the operand writes `s`.
const heapText = ["a left side", "on the heap"].join(" ");
const heapLeft: any = { valueOf: () => heapText };
function leftOnHeap(rounds: number): string {
  let s: any = "";
  let out = "";
  const last: any = {
    valueOf() {
      for (let i = 0; i < once; i++) s = s + "x" + "y";
      return 1;
    },
  };
  for (let i = 0; i < rounds; i++) {
    s = heapLeft;
    s = s + "-" + last;
    out += s + "|";
  }
  return out;
}
console.log(leftOnHeap(3));

// Every operand is a string on the heap, so the append in the conversion grows
// the string that the `+` has read already in place.
function growsInPlace(rounds: number): string {
  let s = "a string";
  const text = heapText + ";";
  const o: any = {
    valueOf() {
      for (let i = 0; i < once; i++) s = s + text + text;
      return text;
    },
  };
  for (let i = 0; i < rounds; i++) s = s + text + o;
  return s;
}
const inPlace = growsInPlace(20);
console.log(inPlace === "a string" + (heapText + ";").repeat(40), inPlace.length);

// The left side converts to a string that a variable holds and that has room for
// more: the append must not write into it. `s` is not known to be a string, so
// the first operand has to be one.
const piece = ["a piece", "on the heap"].join(" ");
function keepsTheConverted(appends: number, rounds: number): string {
  let kept = "";
  for (let i = 0; i < appends; i++) kept = kept + piece + piece;
  const held: any = { valueOf: () => kept };
  let last = "";
  const built: any = {
    valueOf() {
      let t = "";
      for (let i = 0; i < appends; i++) t = t + piece + piece;
      last = t;
      return t;
    },
  };
  const lengths: number[] = [];
  let s: any = "";
  for (let i = 0; i < rounds; i++) {
    s = held;
    s = s + String(piece) + piece;
    lengths.push(kept.length, s.length);
    s = built;
    s = s + String(piece) + piece;
    lengths.push(last.length, s.length);
  }
  return lengths.join(" ");
}
console.log(keepsTheConverted(5, 3));

// The conversion keeps the string that it has appended to.
function keeps(rounds: number, end: any): string {
  let s = "a string on the heap";
  const saved: string[] = [];
  const o: any = {
    valueOf() {
      for (let i = 0; i < once; i++) s = s + "x" + "y";
      saved.push(s);
      return "V";
    },
  };
  for (let i = 0; i < rounds; i++) s = s + "." + o + end;
  for (let i = 0; i < rounds; i++) s = s + "." + o + last;
  return [...saved, s].join("\n");
}
console.log(keeps(4, ";"));

// Text of every length, and enough rounds for the string to move.
function numbers(n: any): string {
  let s = "";
  for (let i = 0; i < 3000; i++) s = s + "[" + n + "]" + i;
  return s;
}
for (const n of [7, "seven", null]) {
  const s = numbers(n);
  console.log(s.length, s.slice(0, 20), s.slice(-20));
}
