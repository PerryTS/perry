// A property key has one identity whatever produced its text: a literal, a
// slice, charAt, concat, String(), a template, join, a number, JSON.parse.
// The empty key "" is included: a computed "" stored first must be the key a
// literal "" reads (EMPTYKEY1), and the other way round. Short texts (1-5
// characters) may be inline strings, longer ones heap strings.
function mk(parts: string[]): string {
    return parts.join("");
}
const src = mk(["abcde", "01234"]);

type Producer = [string, (t: string) => string];
const producers: Producer[] = [
    ["lit", (t) => t],
    ["slice", (t) => (src + t).slice(src.length)],
    ["substring", (t) => ("xyz" + t).substring(3)],
    ["charAt", (t) => (t.length === 1 ? ("@" + t).charAt(1) : t.split("").map((c) => c.charAt(0)).join(""))],
    ["concat", (t) => "".concat(t.slice(0, 1), t.slice(1))],
    ["String", (t) => String(t)],
    ["template", (t) => `${t}`],
    ["join", (t) => mk(t.split(""))],
    ["json", (t) => Object.keys(JSON.parse(JSON.stringify({ [t]: 1 })))[0]],
    ["repeat", (t) => t.repeat(1)],
];
const texts = ["", "a", "ab", "abc", "abcde", "0", "12", "abcdefgh"];

function lit(t: string): string {
    switch (t) {
        case "": return "";
        case "a": return "a";
        case "ab": return "ab";
        case "abc": return "abc";
        case "abcde": return "abcde";
        case "0": return "0";
        case "12": return "12";
        default: return "abcdefgh";
    }
}

class Box {
    tag = 1;
}

function receivers(): [string, any][] {
    return [
        ["obj", {}],
        ["arr", [] as any],
        ["cls", new Box()],
        ["nullproto", Object.create(null)],
        ["withkeys", { x: 1, y: 2 }],
    ];
}

let mismatches = 0;
const rows: string[] = [];
for (const t of texts) {
    let ok = 0;
    for (const [rname, _] of receivers()) {
        for (const [pa, fa] of producers) {
            for (const [pb, fb] of producers) {
                const o = receivers().find((r) => r[0] === rname)![1];
                const ka = fa(t);
                const kb = fb(t);
                o[ka] = pa;
                const got = [
                    o[kb] === pa,
                    o[lit(t)] === pa,
                    kb in o,
                    Object.prototype.hasOwnProperty.call(o, kb),
                    Reflect.get(o, kb) === pa,
                    Reflect.has(o, kb),
                    Object.getOwnPropertyDescriptor(o, kb)?.value === pa,
                    Object.keys(o).filter((k) => k === t).length === 1,
                ];
                let forIn = 0;
                for (const k in o) if (k === kb) forIn++;
                got.push(forIn === 1);
                o[kb] = pb;
                got.push(o[ka] === pb, Object.keys(o).filter((k) => k === t).length === 1);
                got.push(delete o[kb], !(ka in o), o[ka] === undefined, o[lit(t)] === undefined);
                if (got.every((g) => g)) ok++;
                else {
                    mismatches++;
                    if (mismatches <= 20)
                        rows.push(`MISMATCH ${JSON.stringify(t)} ${rname} set=${pa} get=${pb} ${got.map((g) => (g ? 1 : 0)).join("")}`);
                }
            }
        }
    }
    console.log(JSON.stringify(t), "cases ok", ok);
}
for (const r of rows) console.log(r);
console.log("mismatches", mismatches);

// The literal "" on both sides of a computed store, in straight-line code.
const sso = src.substring(0, 0);
const p: any = {};
p[sso] = "sub";
const e = "";
console.log(p[""], p[e], p[mk([])], p[sso], "" in p, Object.keys(p).length, JSON.stringify(p));
const q: any = { "": "lit" };
console.log(q[""], q[sso], q[mk([])], Object.keys(q).length);
const r: any = {};
r[""] = "litset";
console.log(r[""], r[sso], r[mk([])], Object.keys(r).length);
const a: any[] = [];
(a as any)[sso] = "arr";
(a as any)[String(0)] = "zero";
console.log((a as any)[""], a[0], (a as any)["0"], a.length, Object.keys(a).join("|"));
const n: any = {};
n[String(12)] = 1;
n[(12).toString()] = 2;
n[`${12}`] = 3;
console.log(n["12"], n[12], Object.keys(n).join("|"));
const f = function () {};
const anon: any = {};
anon[(() => {}).name] = "anon";
console.log(anon[""], (() => {}).name === "", Object.keys(anon).length, typeof f);

// Set and Map compare strings by value.
const s = new Set<string>([sso, "", mk([]), e]);
const m = new Map<string, number>([[sso, 1]]);
m.set("", 2);
console.log(s.size, s.has(""), s.has(sso), m.size, m.get(""), m.get(sso), sso === "", sso == "");
