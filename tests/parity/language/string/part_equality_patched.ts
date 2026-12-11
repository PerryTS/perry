// `s.slice(0, n) === t` and `s[i] === "c"` read the keys a program adds
// to String.prototype.

declare const process: any;
const opaque = (v: any): any => (process.argv.length > 1000 ? null : v);
const S: any = String.prototype;
const slice2 = (s: string, a: number, b: number, t: string): boolean => s.slice(a, b) === t;
const substring2 = (s: string, a: number, b: number, t: string): boolean => t === s.substring(a, b);
const substr2 = (s: string, a: number, b: number, t: string): boolean => s.substr(a, b) === t;
const dot = (s: string, i: any): boolean => s[i] === ".";
const notDot = (s: string, i: any): boolean => "." !== s[i];
const attempt = (f: () => unknown): string => {
  try {
    return String(f());
  } catch (e) {
    return (e as Error).name;
  }
};
const log: string[] = [];

const show = (): void =>
  console.log(
    slice2("ab", 0, 2, "ab"), slice2("ab", 0, 2, "S0|2"), substr2("ab", 0, 2, "ab"), substring2("ab", 0, 2, "ab"),
    dot("abc", 1), dot("abc", 41), notDot("abc", 41), dot("abc", -1), dot("abc", 1.5), dot("a.c", 1), log.splice(0).join(),
  );
show();
Object.defineProperty(S, "41", { configurable: true, get() { log.push("41"); return "."; } });
show();
delete S["41"];
S["-1"] = ".";
S["1.5"] = ".";
show();
delete S["-1"];
delete S["1.5"];
show();
