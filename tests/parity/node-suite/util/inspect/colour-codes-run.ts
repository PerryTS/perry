// #18072: `inspect` reads the two codes of a colour and converts them to
// strings. Code the program puts there, also into a colour that Node made, runs
// inside `inspect`, and what it writes is seen after the call.
import { inspect } from "node:util";

const tables: any = inspect;
const box = (key: string) => ({ [inspect.custom]: (_d: any, o: any) => o.stylize("1", key) });
const show = (key: string) => JSON.stringify(inspect(box(key), { colors: true }));

let a: any = { v: 1 };
Object.defineProperty(tables.colors.green, "0", {
  configurable: true,
  get() {
    a = [7, 8];
    return 32;
  },
});
console.log("getter", show("string"), a.v, a.length);

let b: any = { v: 1 };
tables.colors.yellow[0] = {
  toString() {
    b = [7, 8];
    return "93";
  },
};
console.log("object", show("number"), b.v, b.length);

let c: any = { v: 1 };
Object.assign(tables.colors.magenta, [
  {
    toString() {
      c = [7, 8];
      return "95";
    },
  },
]);
console.log("Object.assign", show("date"), c.v, c.length);

let d: any = { v: 1 };
const names = ["cyan", "none"];
tables.colors[names[0]][names.length - 1] = {
  toString() {
    d = [7, 8];
    return "96";
  },
};
console.log("computed keys", show("special"), d.v, d.length);

// A colour of the program, and a colour that is a getter.
let e: any = { v: 1 };
tables.colors.pair = {
  get 0() {
    e = [7, 8];
    return 3;
  },
  1: 4,
};
tables.styles.pair = "pair";
console.log("getter in a new colour", show("pair"), e.v, e.length);

let f: any = { v: 1 };
Object.defineProperty(tables.colors, "mine", {
  configurable: true,
  get() {
    f = [7, 8];
    return [1, 2];
  },
});
tables.styles.mine = "mine";
console.log("getter of a colour", show("mine"), f.v, f.length);

let h: any = { v: 1 };
Object.assign(tables.styles, {
  get returned() {
    return (text: string) => {
      h = [7, 8];
      return "<" + text + ">";
    };
  },
});
console.log("function from a getter", show("returned"), h.v, h.length);

let i: any = { v: 1 };
const codes: any = {};
codes[names.length - 2] = {
  toString() {
    i = [7, 8];
    return "33";
  },
};
Object.assign(tables.colors.white, codes);
tables.styles.white = "white";
console.log("copied under a computed index", show("white"), i.v, i.length);

let g: any = { v: 1 };
Object.setPrototypeOf(tables.styles, {
  inherited: (text: string) => {
    g = [7, 8];
    return "{" + text + "}";
  },
});
console.log("prototype of the styles", show("inherited"), g.v, g.length);
