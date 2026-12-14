// RegExp.prototype members and the Symbol protocol on a family born alone.
const re = /ab+c/gimsuy;
const flags = re.flags;
const src = re.source;
const bits = [re.global, re.ignoreCase, re.multiline, re.dotAll, re.unicode, re.sticky, re.hasIndices];
const str = re.toString();
const d = /(a)(b)?/d.exec("ab");
const matcher = {
  [Symbol.match](s: string) { return ["custom:" + s]; },
  [Symbol.replace](s: string, r: string) { return s + "|" + r; },
  [Symbol.search](s: string) { return s.length; },
  [Symbol.split](s: string) { return s.split(""); },
};
const sm = "zz".match(matcher as any);
const sr = "zz".replace(matcher as any, "q");
const ss = "zzz".search(matcher as any);
const sp = "xy".split(matcher as any);
const viaSym = (/b/g as any)[Symbol.replace]("abcb", "X");
const viaSplit = (/,/ as any)[Symbol.split]("1,2,3");
const viaMatchAll = [...(/o/g as any)[Symbol.matchAll]("foo")].length;
const notRe = { [Symbol.match]: false, toString() { return "/x/"; } };
let startsOk = "";
try { startsOk = String("a/x/b".includes(notRe as any)); } catch (e) { startsOk = (e as Error).constructor.name; }
let throwsOk = "";
try { "abc".startsWith(/a/ as any); } catch (e) { throwsOk = (e as Error).constructor.name; }
console.log(flags, src, bits.join(","), str);
console.log(d && JSON.stringify((d as any).indices));
console.log(JSON.stringify(sm), sr, ss, JSON.stringify(sp));
console.log(viaSym, JSON.stringify(viaSplit), viaMatchAll, startsOk, throwsOk);
console.log(Object.getOwnPropertyNames(RegExp.prototype).sort().join(","));
console.log(typeof (RegExp as any)[Symbol.species], (RegExp as any)[Symbol.species] === RegExp);
console.log(Object.prototype.toString.call(re), String(RegExp.prototype.exec.name));
