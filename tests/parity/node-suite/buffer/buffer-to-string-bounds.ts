const buf: any = Buffer.from("hello");
let calls = "";
function bound(tag: string, value: any): any {
  return { valueOf() { calls += tag; return value; } };
}
function read(label: string, start: any, end: any, encoding: any = "utf8") {
  calls = "";
  try {
    const result = buf.toString(encoding, start, end);
    console.log(label, "[" + result + "]", "[" + calls + "]");
  } catch (e: any) {
    console.log(label, e.name, "[" + calls + "]");
  }
}
read("objects", bound("s", 1), bound("e", 3));
read("undefined", undefined, undefined);
read("nan start", NaN, 3);
read("nan end", 1, NaN);
read("negative", bound("s", -2), bound("e", -1));
read("long end", bound("s", 0), bound("e", 6));
read("at length", bound("s", 5), bound("e", 3));
read("long start", bound("s", 6), Symbol());
read("strings", "1.9", "4.5");
read("invalid strings", "bad", "bad");
read("symbol start", Symbol(), bound("e", 3));
read("symbol end", bound("s", 1), Symbol());
const bad = { valueOf() { calls += "!"; throw new RangeError("bound"); } };
read("throws start", bad, bound("e", 3));
read("throws end", bound("s", 1), bad);
read("empty before encoding", 2, 1, "invalid");
read("hex", bound("s", 1), bound("e", 3), "hex");
let i = 0;
read("changing", { valueOf() { calls += "s"; return ++i; } },
                 { valueOf() { calls += "e"; return ++i; } });
read("bigint clamped", -1n, 10n);
read("bigint truncated", 1n, 3);
read("end bigint", 1, 3n);
console.log("prototype", Buffer.prototype.toString.call(buf, "utf8", bound("s", 1), bound("e", 3)));
read("encoding last", bound("s", 1), bound("e", 3), bound("c", "hex"));
read("unknown encoding", bound("s", 1), bound("e", 3), "invalid");
let j = 0;
read("start changes sign", { valueOf() { calls += "s"; return ++j < 3 ? 1 : -1; } }, 4);
let k = 0;
read("end grows", 0, { valueOf() { calls += "e"; return ++k === 1 ? 2 : 7; } });
