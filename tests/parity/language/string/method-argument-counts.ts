// A string method called without its first argument compiles and reads
// `undefined`; arguments past the last one are evaluated and ignored.
const log: string[] = [];
const seen = (name: string, value: any) => (log.push(name), value);
const text: any = "abcabc";
const other = "é-ß" as any;

console.log(JSON.stringify([text.repeat(), text.substr(), text.padStart(), text.padEnd()]));
console.log(JSON.stringify([other.repeat(), other.substr(), ("x" as any).repeat(), (`${other}!` as any).substr()]));
console.log(JSON.stringify([text.repeat(2, seen("repeat", 1)), text.substr(1, 2, seen("substr", 1))]));

// A receiver that is a string on one path only keeps its own method.
class Tape {
  repeat() {
    return "tape " + arguments.length;
  }
  substr() {
    return "tape " + arguments.length;
  }
}
for (const value of [new Tape(), "ab"] as any[]) console.log(JSON.stringify([value.repeat(), value.substr()]));

console.log(log.join(", "));
