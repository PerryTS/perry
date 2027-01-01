// A global `match` reads and writes what the RegExp protocol says, whether or
// not a program can watch it.
const date = /[yMd]o|(\w)\1*|''|'(''|[^'])+('|$)|./g;
date.lastIndex = 5;
console.log("yyyy-MM-dd 'at' do".match(date), date.lastIndex);
console.log("none".match(/\d/g), "\u{1F600}a".match(/(?:)/gu), "\u{1F600}a".match(/(?:)/g));

const sticky = /a/gy;
console.log("aaba".match(sticky), sticky.lastIndex);

const watched: any = /a|b/g;
const seen: number[] = [];
watched.exec = function (text: string) {
  seen.push(this.lastIndex);
  return RegExp.prototype.exec.call(this, text);
};
console.log("abc a".match(watched), seen);

let turns = 0;
const failing: any = /a/g;
failing.exec = function (text: string) {
  if (++turns === 3) throw new Error("third");
  return RegExp.prototype.exec.call(this, text);
};
try {
  "aaaa".match(failing);
} catch (error: any) {
  console.log(error.message, failing.lastIndex);
}

class Counted extends RegExp {
  calls = 0;
  exec(text: string) {
    this.calls++;
    return super.exec(text);
  }
}
const counted = new Counted("\\d", "g");
console.log("1a2".match(counted), counted.calls);

const frozen = Object.freeze(/a/g);
try {
  "a".match(frozen);
} catch (error: any) {
  console.log(error.name);
}

const reset = /a/g;
const text = { toString: () => ((reset.lastIndex = 2), "aaa") };
console.log(String.prototype.match.call(text, reset), reset.lastIndex);

const list: any = "a-b".match(/\w/g);
list.push("c");
list[0] += "!";
console.log(list, Object.keys(list), "index" in list);
