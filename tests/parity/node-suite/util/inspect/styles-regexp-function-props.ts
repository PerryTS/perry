// styles.regexp is highlightRegExp; a function's own keys break past breakLength.
import util from "node:util";
console.log(util.inspect.styles);
const r: any = util.inspect.styles.regexp;
console.log(typeof r, r.name, r.length, r.colors);
console.log(Object.keys(util.inspect.styles));
console.log(util.inspect.styles.regexp);
function f() {}
(f as any).colors = ["green", "red", "yellow", "cyan", "magenta"];
console.log(f);
console.log({ f });
(f as any).a = 1;
console.log({ f });
