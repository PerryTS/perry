// Every parser of text gets characters of two, three and four bytes at every
// position of an input it knows, in place of the text there and between it. A
// parser that cuts its input by bytes has to notice; none may end the process.
import { format } from "node:util";

const parsers: Record<string, [(text: string) => unknown, string[]]> = {
  date: [(t) => Date.parse(t), ["2026-12-23", "2026-12-23T10:20:30.456+0800", "2026/12/23 10:20 +08:00"]],
  // Which words a date with a month name may hold is another matter: these
  // only have to give a number.
  namedDate: [(t) => typeof Date.parse(t), ["Wed, 23 Dec 2026 10:20:30 GMT+0800", "December 23, 2026"]],
  params: [(t) => [...new URLSearchParams(t)], ["a=%4&b=%zz", "a=100%"]],
  // Beside a valid escape and an invalid one ("%41%é") Node turns "é" into
  // U+FFFD; the URL
  // standard keeps it. So these only have to give a string.
  escapedParams: [(t) => typeof new URLSearchParams(t).toString(), ["a=%41%42&b=%E6%97%A5"]],
  search: [(t) => new URL("http://h/p?" + t).searchParams.get("a"), ["a=%41%42"]],
  format: [(t) => format(t, 1, 2), ["%s-%d%%%j", "50%"]],
  decode: [(t) => decodeURIComponent(t), ["%41%E6%97%A5%42"]],
  unescape: [(t) => unescape(t), ["%41%u65E5%42"]],
  number: [(t) => [Number(t), parseInt(t, 16), parseFloat(t)], ["0x1f", "-12.5e+3", "Infinity"]],
  bigint: [(t) => String(BigInt(t)), ["0x1f", "-125"]],
  hex: [(t) => Buffer.from(t, "hex").toString("hex"), ["0a1b2c"]],
  json: [(t) => JSON.stringify(JSON.parse(t)), ['{"a":"\\u65e5\\n","b":-1.5e3}']],
};

for (const [name, [parse, inputs]] of Object.entries(parsers)) {
  for (const input of inputs) {
    let results = "";
    for (const wide of ["é", "日", "😀"]) {
      for (let at = 0; at <= input.length; at++) {
        for (const rest of [at, at + 1, at + 2]) {
          let result: string;
          try {
            result = JSON.stringify(parse(input.slice(0, at) + wide + input.slice(rest))) ?? "undefined";
          } catch (error) {
            result = (error as Error).name;
          }
          results += result + "\n";
        }
      }
    }
    let hash = 0;
    for (let i = 0; i < results.length; i++) hash = (Math.imul(hash, 31) + results.charCodeAt(i)) | 0;
    console.log(name, input, results.length, hash);
  }
}
