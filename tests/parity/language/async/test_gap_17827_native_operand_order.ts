// Every native call form with two or more operands: the operands to the left of
// an `await` or `yield` run before it (#17827), wherever the suspension stands.
import path from "node:path"; import fs from "node:fs"; import util from "node:util"; import crypto from "node:crypto"; import events from "node:events"; import assert from "node:assert";
const log: string[] = []; const a = (n: string): any => { log.push(n); return n; }; const b = async (n: string): Promise<any> => { log.push(n); return n; };
const at = (n: string, x: any) => { log.push("(" + n + ")"); return x; };
const fn = (x: any): any => at("fn", () => 0), mk = (x: any): any[] => at("mk", [1, 2]), str = (x: any): string => at("str", "a1b2"), rx = (x: any): RegExp => at("rx", /[0-9]/g), num = (x: any): number => at("num", 5), obj = (x: any): any => at("obj", {}), nobj = (x: any): any => at("nobj", { "2": 1 }), obj2 = (x: any): any => at("obj2", { value: { value: 1 } }), map = (x: any): Map<any, any> => at("map", new Map()), set = (x: any): Set<any> => at("set", new Set()), ctor = (x: any): any => at("ctor", class {}), date = (x: any): Date => at("date", new Date(0)), usp = (x: any): URLSearchParams => at("usp", new URLSearchParams()), enc = (x: any): any => at("enc", "utf8"), buf = (x: any): Buffer => at("buf", Buffer.alloc(4)), u8 = (x: any): Uint8Array => at("u8", new Uint8Array(4));
const A: any[] = [1, 2, 3], M = new Map<any, any>(), S = "s1", N: number[] = [1, 2, 1, 2], U = new Uint8Array(4), BF = Buffer.alloc(4), Q = new URLSearchParams(), T = new Date(0); let v: any; class K { constructor(...r: any[]) {} static s(...r: any[]) { return r.length; } }
const out = (n: string, r: any) => { let t: string; try { t = String(r); } catch (e: any) { t = e.name; } console.log(n + " | " + log.splice(0).join() + " | " + t); };
const fail = (n: string, e: any) => console.log(n + " | " + log.splice(0).join() + " | " + e.name);
async function A0_2() { try { out("indexOf await 2", ["x","1"].indexOf(a("1"),(await b("2")))); } catch (e) { fail("indexOf await 2", e); } }
async function A1_2() { try { out("includes await 2", ["x"].includes(a("1"),(await b("2")))); } catch (e) { fail("includes await 2", e); } }
async function A2_2() { try { out("lastIndexOf await 2", ["x"].lastIndexOf(a("1"),(await b("2")))); } catch (e) { fail("lastIndexOf await 2", e); } }
async function A3_2() { try { out("slice await 2", [1,2,3].slice(a("1"),(await b("2")))); } catch (e) { fail("slice await 2", e); } }
async function A4_2() { try { out("splice await 2", A.splice(a("1"),(await b("2")),a("3"))); } catch (e) { fail("splice await 2", e); } }
async function A4_3() { try { out("splice await 3", A.splice(a("1"),a("2"),(await b("3")))); } catch (e) { fail("splice await 3", e); } }
async function A5_2() { try { out("toSpliced await 2", [1,2,3].toSpliced(a("1"),(await b("2")),a("3"))); } catch (e) { fail("toSpliced await 2", e); } }
async function A5_3() { try { out("toSpliced await 3", [1,2,3].toSpliced(a("1"),a("2"),(await b("3")))); } catch (e) { fail("toSpliced await 3", e); } }
async function A6_2() { try { out("with await 2", [1,2,3].with(a("1"),(await b("2")))); } catch (e) { fail("with await 2", e); } }
async function A7_2() { try { out("copyWithin await 2", [1,2,3].copyWithin(a("1"),(await b("2")),a("3"))); } catch (e) { fail("copyWithin await 2", e); } }
async function A7_3() { try { out("copyWithin await 3", [1,2,3].copyWithin(a("1"),a("2"),(await b("3")))); } catch (e) { fail("copyWithin await 3", e); } }
async function A8_2() { try { out("fill await 2", [1,2,3].fill(a("1"),(await b("2")),a("3"))); } catch (e) { fail("fill await 2", e); } }
async function A8_3() { try { out("fill await 3", [1,2,3].fill(a("1"),a("2"),(await b("3")))); } catch (e) { fail("fill await 3", e); } }
async function A9_2() { try { out("push await 2", A.push(a("1"),(await b("2")))); } catch (e) { fail("push await 2", e); } }
async function A10_2() { try { out("unshift await 2", A.unshift(a("1"),(await b("2")))); } catch (e) { fail("unshift await 2", e); } }
async function A11_2() { try { out("concat await 2", [1].concat(a("1"),(await b("2")))); } catch (e) { fail("concat await 2", e); } }
async function A12_2() { try { out("map await 2", [1].map(fn(a("1")),(await b("2")))); } catch (e) { fail("map await 2", e); } }
async function A13_2() { try { out("reduce await 2", [1].reduce(fn(a("1")),(await b("2")))); } catch (e) { fail("reduce await 2", e); } }
async function A14_2() { try { out("reduceRight await 2", [1].reduceRight(fn(a("1")),(await b("2")))); } catch (e) { fail("reduceRight await 2", e); } }
async function A15_2() { try { out("find await 2", [1].find(fn(a("1")),(await b("2")))); } catch (e) { fail("find await 2", e); } }
async function A16_2() { try { out("at await 2", mk(a("1")).at((await b("2")))); } catch (e) { fail("at await 2", e); } }
async function A17_2() { try { out("join await 2", mk(a("1")).join((await b("2")))); } catch (e) { fail("join await 2", e); } }
async function A18_2() { try { out("sort await 2", mk(a("1")).sort(fn((await b("2"))))); } catch (e) { fail("sort await 2", e); } }
async function A19_2() { try { out("flatMap await 2", mk(a("1")).flatMap(fn((await b("2"))))); } catch (e) { fail("flatMap await 2", e); } }
async function A20_2() { try { out("forEach await 2", mk(a("1")).forEach(fn((await b("2"))))); } catch (e) { fail("forEach await 2", e); } }
async function A21_2() { try { out("Array.from await 2", Array.from(mk(a("1")),fn((await b("2"))),a("3"))); } catch (e) { fail("Array.from await 2", e); } }
async function A21_3() { try { out("Array.from await 3", Array.from(mk(a("1")),fn(a("2")),(await b("3")))); } catch (e) { fail("Array.from await 3", e); } }
async function A22_2() { try { out("Array.of await 2", Array.of(a("1"),(await b("2")))); } catch (e) { fail("Array.of await 2", e); } }
async function A23_2() { try { out("stringify await 2", JSON.stringify(a("1"),(await b("2")),a("3"))); } catch (e) { fail("stringify await 2", e); } }
async function A23_3() { try { out("stringify await 3", JSON.stringify(a("1"),a("2"),(await b("3")))); } catch (e) { fail("stringify await 3", e); } }
async function A24_2() { try { out("stringify2 await 2", JSON.stringify(a("1"),(await b("2")))); } catch (e) { fail("stringify2 await 2", e); } }
async function A25_2() { try { out("parse await 2", JSON.parse(String(a("1")),fn((await b("2"))))); } catch (e) { fail("parse await 2", e); } }
async function A26_2() { try { out("replace await 2", String(a("1")).replace((await b("2")),a("3"))); } catch (e) { fail("replace await 2", e); } }
async function A26_3() { try { out("replace await 3", String(a("1")).replace(a("2"),(await b("3")))); } catch (e) { fail("replace await 3", e); } }
async function A27_2() { try { out("replace re await 2", "a1".replace(/1/,String(a("1"))+(await b("2")))); } catch (e) { fail("replace re await 2", e); } }
async function A28_2() { try { out("replaceAll await 2", "a1".replaceAll(a("1"),(await b("2")))); } catch (e) { fail("replaceAll await 2", e); } }
async function A29_2() { try { out("replace re2 await 2", S.replace(rx(a("1")),(await b("2")))); } catch (e) { fail("replace re2 await 2", e); } }
async function A30_2() { try { out("split await 2", "a1b".split(a("1"),(await b("2")))); } catch (e) { fail("split await 2", e); } }
async function A31_2() { try { out("match await 2", str(a("1")).match(rx((await b("2"))))); } catch (e) { fail("match await 2", e); } }
async function A32_2() { try { out("matchAll await 2", [...str(a("1")).matchAll(rx((await b("2"))))].length); } catch (e) { fail("matchAll await 2", e); } }
async function A33_2() { try { out("substring await 2", "abcdef".substring(a("1"),(await b("2")))); } catch (e) { fail("substring await 2", e); } }
async function A34_2() { try { out("substr await 2", "abcdef".substr(a("1"),(await b("2")))); } catch (e) { fail("substr await 2", e); } }
async function A35_2() { try { out("str slice await 2", str(a("1")).slice((await b("2")),a("3"))); } catch (e) { fail("str slice await 2", e); } }
async function A35_3() { try { out("str slice await 3", str(a("1")).slice(a("2"),(await b("3")))); } catch (e) { fail("str slice await 3", e); } }
async function A36_2() { try { out("padStart await 2", "a".padStart(a("1"),(await b("2")))); } catch (e) { fail("padStart await 2", e); } }
async function A37_2() { try { out("padEnd await 2", "a".padEnd(a("1"),(await b("2")))); } catch (e) { fail("padEnd await 2", e); } }
async function A38_2() { try { out("str indexOf await 2", "a1".indexOf(a("1"),(await b("2")))); } catch (e) { fail("str indexOf await 2", e); } }
async function A39_2() { try { out("startsWith await 2", "a1".startsWith(a("1"),(await b("2")))); } catch (e) { fail("startsWith await 2", e); } }
async function A40_2() { try { out("endsWith await 2", "a1".endsWith(a("1"),(await b("2")))); } catch (e) { fail("endsWith await 2", e); } }
async function A41_2() { try { out("str includes await 2", "a1".includes(a("1"),(await b("2")))); } catch (e) { fail("str includes await 2", e); } }
async function A42_2() { try { out("charAt await 2", str(a("1")).charAt((await b("2")))); } catch (e) { fail("charAt await 2", e); } }
async function A43_2() { try { out("codePointAt await 2", str(a("1")).codePointAt((await b("2")))); } catch (e) { fail("codePointAt await 2", e); } }
async function A44_2() { try { out("localeCompare await 2", str(a("1")).localeCompare((await b("2")))); } catch (e) { fail("localeCompare await 2", e); } }
async function A45_2() { try { out("fromCharCode await 2", String.fromCharCode(a("1"),(await b("2")))); } catch (e) { fail("fromCharCode await 2", e); } }
async function A46_2() { try { out("fromCodePoint await 2", String.fromCodePoint(+a("1"),+(await b("2")))); } catch (e) { fail("fromCodePoint await 2", e); } }
async function A47_2() { try { out("raw await 2", String.raw({raw:["a","b","c"]} as any,a("1"),(await b("2")))); } catch (e) { fail("raw await 2", e); } }
async function A48_2() { try { out("str concat await 2", "a".concat(a("1"),(await b("2")))); } catch (e) { fail("str concat await 2", e); } }
async function A49_2() { try { out("parseInt await 2", parseInt(a("1"),(await b("2")))); } catch (e) { fail("parseInt await 2", e); } }
async function A50_2() { try { out("Number.parseInt await 2", Number.parseInt(a("1"),(await b("2")))); } catch (e) { fail("Number.parseInt await 2", e); } }
async function A51_2() { try { out("toFixed await 2", num(a("1")).toFixed((await b("2")))); } catch (e) { fail("toFixed await 2", e); } }
async function A52_2() { try { out("num toString await 2", num(a("1")).toString((await b("2")))); } catch (e) { fail("num toString await 2", e); } }
async function A53_2() { try { out("pow await 2", Math.pow(a("1"),(await b("2")))); } catch (e) { fail("pow await 2", e); } }
async function A54_2() { try { out("** await 2", (+a("1"))**(+(await b("2")))); } catch (e) { fail("** await 2", e); } }
async function A55_2() { try { out("imul await 2", Math.imul(a("1"),(await b("2")))); } catch (e) { fail("imul await 2", e); } }
async function A56_2() { try { out("atan2 await 2", Math.atan2(a("1"),(await b("2")))); } catch (e) { fail("atan2 await 2", e); } }
async function A57_2() { try { out("max await 2", Math.max(a("1"),(await b("2")))); } catch (e) { fail("max await 2", e); } }
async function A58_2() { try { out("hypot await 2", Math.hypot(a("1"),(await b("2")))); } catch (e) { fail("hypot await 2", e); } }
async function A59_2() { try { out("Object.is await 2", Object.is(a("1"),(await b("2")))); } catch (e) { fail("Object.is await 2", e); } }
async function A60_2() { try { out("hasOwn await 2", Object.hasOwn(obj(a("1")),(await b("2")))); } catch (e) { fail("hasOwn await 2", e); } }
async function A61_2() { try { out("hasOwnProperty await 2", obj(a("1")).hasOwnProperty((await b("2")))); } catch (e) { fail("hasOwnProperty await 2", e); } }
async function A62_2() { try { out("setPrototypeOf await 2", typeof Object.setPrototypeOf(obj(a("1")),obj((await b("2"))))); } catch (e) { fail("setPrototypeOf await 2", e); } }
async function A63_2() { try { out("defineProperty await 2", typeof Object.defineProperty(obj(a("1")),(await b("2")),{value:a("3")})); } catch (e) { fail("defineProperty await 2", e); } }
async function A63_3() { try { out("defineProperty await 3", typeof Object.defineProperty(obj(a("1")),a("2"),{value:(await b("3"))})); } catch (e) { fail("defineProperty await 3", e); } }
async function A64_2() { try { out("defineProperties await 2", typeof Object.defineProperties(obj(a("1")),obj2((await b("2"))))); } catch (e) { fail("defineProperties await 2", e); } }
async function A65_2() { try { out("getOwnPropertyDescriptor await 2", typeof Object.getOwnPropertyDescriptor(obj(a("1")),(await b("2")))); } catch (e) { fail("getOwnPropertyDescriptor await 2", e); } }
async function A66_2() { try { out("create await 2", typeof Object.create(obj(a("1")),obj2((await b("2"))))); } catch (e) { fail("create await 2", e); } }
async function A67_2() { try { out("assign await 2", typeof Object.assign(obj(a("1")),obj((await b("2"))),a("3"))); } catch (e) { fail("assign await 2", e); } }
async function A67_3() { try { out("assign await 3", typeof Object.assign(obj(a("1")),obj(a("2")),(await b("3")))); } catch (e) { fail("assign await 3", e); } }
async function A68_2() { try { out("groupBy await 2", typeof Object.groupBy(mk(a("1")),fn((await b("2"))))); } catch (e) { fail("groupBy await 2", e); } }
async function A69_2() { try { out("Map.groupBy await 2", Map.groupBy(mk(a("1")),fn((await b("2")))).size); } catch (e) { fail("Map.groupBy await 2", e); } }
async function A70_2() { try { out("map.set await 2", M.set(a("1"),(await b("2"))).size); } catch (e) { fail("map.set await 2", e); } }
async function A71_2() { try { out("map get await 2", map(a("1")).get((await b("2")))); } catch (e) { fail("map get await 2", e); } }
async function A72_2() { try { out("map has await 2", map(a("1")).has((await b("2")))); } catch (e) { fail("map has await 2", e); } }
async function A73_2() { try { out("map delete await 2", map(a("1")).delete((await b("2")))); } catch (e) { fail("map delete await 2", e); } }
async function A74_2() { try { out("set has await 2", set(a("1")).has((await b("2")))); } catch (e) { fail("set has await 2", e); } }
async function A75_2() { try { out("set add await 2", set(a("1")).add((await b("2"))).size); } catch (e) { fail("set add await 2", e); } }
async function A76_2() { try { out("set delete await 2", set(a("1")).delete((await b("2")))); } catch (e) { fail("set delete await 2", e); } }
async function A77_2() { try { out("weakmap await 2", typeof new WeakMap().set(obj(a("1")),(await b("2")))); } catch (e) { fail("weakmap await 2", e); } }
async function A78_2() { try { out("Reflect.get await 2", Reflect.get(obj(a("1")),(await b("2")),a("3"))); } catch (e) { fail("Reflect.get await 2", e); } }
async function A78_3() { try { out("Reflect.get await 3", Reflect.get(obj(a("1")),a("2"),(await b("3")))); } catch (e) { fail("Reflect.get await 3", e); } }
async function A79_2() { try { out("Reflect.set await 2", Reflect.set(obj(a("1")),(await b("2")),a("3"))); } catch (e) { fail("Reflect.set await 2", e); } }
async function A79_3() { try { out("Reflect.set await 3", Reflect.set(obj(a("1")),a("2"),(await b("3")))); } catch (e) { fail("Reflect.set await 3", e); } }
async function A80_2() { try { out("Reflect.has await 2", Reflect.has(obj(a("1")),(await b("2")))); } catch (e) { fail("Reflect.has await 2", e); } }
async function A81_2() { try { out("Reflect.apply await 2", Reflect.apply(fn(a("1")),(await b("2")),mk(a("3")))); } catch (e) { fail("Reflect.apply await 2", e); } }
async function A81_3() { try { out("Reflect.apply await 3", Reflect.apply(fn(a("1")),a("2"),mk((await b("3"))))); } catch (e) { fail("Reflect.apply await 3", e); } }
async function A82_2() { try { out("Reflect.construct await 2", typeof Reflect.construct(ctor(a("1")),mk((await b("2"))))); } catch (e) { fail("Reflect.construct await 2", e); } }
async function A83_2() { try { out("Reflect.defineProperty await 2", Reflect.defineProperty(obj(a("1")),(await b("2")),obj2(a("3")))); } catch (e) { fail("Reflect.defineProperty await 2", e); } }
async function A83_3() { try { out("Reflect.defineProperty await 3", Reflect.defineProperty(obj(a("1")),a("2"),obj2((await b("3"))))); } catch (e) { fail("Reflect.defineProperty await 3", e); } }
async function A84_2() { try { out("Reflect.deleteProperty await 2", Reflect.deleteProperty(obj(a("1")),(await b("2")))); } catch (e) { fail("Reflect.deleteProperty await 2", e); } }
async function A85_2() { try { out("Reflect.gOPD await 2", typeof Reflect.getOwnPropertyDescriptor(obj(a("1")),(await b("2")))); } catch (e) { fail("Reflect.gOPD await 2", e); } }
async function A86_2() { try { out("Reflect.setProto await 2", Reflect.setPrototypeOf(obj(a("1")),obj((await b("2"))))); } catch (e) { fail("Reflect.setProto await 2", e); } }
async function A87_2() { try { out("Proxy await 2", typeof new Proxy(obj(a("1")),obj2((await b("2"))))); } catch (e) { fail("Proxy await 2", e); } }
async function A88_2() { try { out("Proxy.revocable await 2", typeof Proxy.revocable(obj(a("1")),obj2((await b("2"))))); } catch (e) { fail("Proxy.revocable await 2", e); } }
async function A89_2() { try { out("fn call await 2", fn(a("1")).call((await b("2")),a("3"))); } catch (e) { fail("fn call await 2", e); } }
async function A89_3() { try { out("fn call await 3", fn(a("1")).call(a("2"),(await b("3")))); } catch (e) { fail("fn call await 3", e); } }
async function A90_2() { try { out("fn apply await 2", fn(a("1")).apply((await b("2")),mk(a("3")))); } catch (e) { fail("fn apply await 2", e); } }
async function A90_3() { try { out("fn apply await 3", fn(a("1")).apply(a("2"),mk((await b("3"))))); } catch (e) { fail("fn apply await 3", e); } }
async function A91_2() { try { out("fn bind await 2", typeof fn(a("1")).bind((await b("2")),a("3"))); } catch (e) { fail("fn bind await 2", e); } }
async function A91_3() { try { out("fn bind await 3", typeof fn(a("1")).bind(a("2"),(await b("3")))); } catch (e) { fail("fn bind await 3", e); } }
async function A92_2() { try { out("RegExp await 2", String(new RegExp(a("1"),"g"+(await b("2")).slice(9)))); } catch (e) { fail("RegExp await 2", e); } }
async function A93_2() { try { out("RegExp call await 2", String(RegExp(a("1"),""+(await b("2")).slice(9)))); } catch (e) { fail("RegExp call await 2", e); } }
async function A94_2() { try { out("re exec await 2", rx(a("1")).exec((await b("2")))?.[0]); } catch (e) { fail("re exec await 2", e); } }
async function A95_2() { try { out("re test await 2", rx(a("1")).test((await b("2")))); } catch (e) { fail("re test await 2", e); } }
async function A96_2() { try { out("Date await 2", typeof new Date(a("1") as any,(await b("2")) as any,a("3") as any)); } catch (e) { fail("Date await 2", e); } }
async function A96_3() { try { out("Date await 3", typeof new Date(a("1") as any,a("2") as any,(await b("3")) as any)); } catch (e) { fail("Date await 3", e); } }
async function A97_2() { try { out("Date.UTC await 2", Date.UTC(+a("1"),+(await b("2")),+a("3"))); } catch (e) { fail("Date.UTC await 2", e); } }
async function A97_3() { try { out("Date.UTC await 3", Date.UTC(+a("1"),+a("2"),+(await b("3")))); } catch (e) { fail("Date.UTC await 3", e); } }
async function A98_2() { try { out("setHours await 2", typeof date(a("1")).setHours(+(await b("2")),+a("3"))); } catch (e) { fail("setHours await 2", e); } }
async function A98_3() { try { out("setHours await 3", typeof date(a("1")).setHours(+a("2"),+(await b("3")))); } catch (e) { fail("setHours await 3", e); } }
async function A99_2() { try { out("setFullYear await 2", typeof date(a("1")).setFullYear(+(await b("2")),+a("3"))); } catch (e) { fail("setFullYear await 2", e); } }
async function A99_3() { try { out("setFullYear await 3", typeof date(a("1")).setFullYear(+a("2"),+(await b("3")))); } catch (e) { fail("setFullYear await 3", e); } }
async function A100_2() { try { out("Error await 2", new Error(a("1"),{cause:(await b("2"))}).cause); } catch (e) { fail("Error await 2", e); } }
async function A101_2() { try { out("AggregateError await 2", new AggregateError(mk(a("1")),(await b("2"))).message); } catch (e) { fail("AggregateError await 2", e); } }
async function A102_2() { try { out("TypeError await 2", new TypeError(a("1"),obj((await b("2")))).message); } catch (e) { fail("TypeError await 2", e); } }
async function A103_2() { try { out("URL await 2", new URL(a("1"),"http://a/"+(await b("2"))).href); } catch (e) { fail("URL await 2", e); } }
async function A104_2() { try { out("URL.canParse await 2", URL.canParse(a("1"),"http://a/"+(await b("2")))); } catch (e) { fail("URL.canParse await 2", e); } }
async function A105_2() { try { out("usp set await 2", usp(a("1")).set((await b("2")),a("3"))); } catch (e) { fail("usp set await 2", e); } }
async function A105_3() { try { out("usp set await 3", usp(a("1")).set(a("2"),(await b("3")))); } catch (e) { fail("usp set await 3", e); } }
async function A106_2() { try { out("usp append await 2", usp(a("1")).append((await b("2")),a("3"))); } catch (e) { fail("usp append await 2", e); } }
async function A106_3() { try { out("usp append await 3", usp(a("1")).append(a("2"),(await b("3")))); } catch (e) { fail("usp append await 3", e); } }
async function A107_2() { try { out("usp get await 2", usp(a("1")).get((await b("2")))); } catch (e) { fail("usp get await 2", e); } }
async function A108_2() { try { out("usp has await 2", usp(a("1")).has((await b("2")),a("3"))); } catch (e) { fail("usp has await 2", e); } }
async function A108_3() { try { out("usp has await 3", usp(a("1")).has(a("2"),(await b("3")))); } catch (e) { fail("usp has await 3", e); } }
async function A109_2() { try { out("usp delete await 2", usp(a("1")).delete((await b("2")),a("3"))); } catch (e) { fail("usp delete await 2", e); } }
async function A109_3() { try { out("usp delete await 3", usp(a("1")).delete(a("2"),(await b("3")))); } catch (e) { fail("usp delete await 3", e); } }
async function A110_2() { try { out("Buffer.from await 2", Buffer.from(a("1"),enc((await b("2")))).length); } catch (e) { fail("Buffer.from await 2", e); } }
async function A111_2() { try { out("Buffer.alloc await 2", Buffer.alloc(+a("1"),(await b("2")),enc(a("3"))).length); } catch (e) { fail("Buffer.alloc await 2", e); } }
async function A111_3() { try { out("Buffer.alloc await 3", Buffer.alloc(+a("1"),a("2"),enc((await b("3")))).length); } catch (e) { fail("Buffer.alloc await 3", e); } }
async function A112_2() { try { out("byteLength await 2", Buffer.byteLength(a("1"),enc((await b("2"))))); } catch (e) { fail("byteLength await 2", e); } }
async function A113_2() { try { out("Buffer.concat await 2", Buffer.concat([buf(a("1"))],+(await b("2"))).length); } catch (e) { fail("Buffer.concat await 2", e); } }
async function A114_2() { try { out("buf toString await 2", buf(a("1")).toString(enc((await b("2")))).length); } catch (e) { fail("buf toString await 2", e); } }
async function A115_2() { try { out("buf slice await 2", buf(a("1")).slice(+(await b("2")),+a("3")).length); } catch (e) { fail("buf slice await 2", e); } }
async function A115_3() { try { out("buf slice await 3", buf(a("1")).slice(+a("2"),+(await b("3"))).length); } catch (e) { fail("buf slice await 3", e); } }
async function A116_2() { try { out("buf fill await 2", buf(a("1")).fill((await b("2"))).length); } catch (e) { fail("buf fill await 2", e); } }
async function A117_2() { try { out("buf write await 2", buf(a("1")).write((await b("2")),0)); } catch (e) { fail("buf write await 2", e); } }
async function A118_2() { try { out("buf copy await 2", buf(a("1")).copy(buf((await b("2"))),0)); } catch (e) { fail("buf copy await 2", e); } }
async function A119_2() { try { out("buf equals await 2", buf(a("1")).equals(buf((await b("2"))))); } catch (e) { fail("buf equals await 2", e); } }
async function A120_2() { try { out("buf index await 2", buf(a("1"))[+(await b("2"))]); } catch (e) { fail("buf index await 2", e); } }
async function A121_2() { try { out("Buffer.compare await 2", Buffer.compare(buf(a("1")),buf((await b("2"))))); } catch (e) { fail("Buffer.compare await 2", e); } }
async function A122_2() { try { out("u8 set await 2", u8(a("1"))[+(await b("2"))]=+a("3")); } catch (e) { fail("u8 set await 2", e); } }
async function A122_3() { try { out("u8 set await 3", u8(a("1"))[+a("2")]=+(await b("3"))); } catch (e) { fail("u8 set await 3", e); } }
async function A123_2() { try { out("u8 get await 2", u8(a("1"))[+(await b("2"))]); } catch (e) { fail("u8 get await 2", e); } }
async function A124_2() { try { out("u8 fill await 2", u8(a("1")).fill(+(await b("2"))).length); } catch (e) { fail("u8 fill await 2", e); } }
async function A125_2() { try { out("typed await 2", new Uint8Array(new ArrayBuffer(8),+a("1"),+(await b("2"))).length); } catch (e) { fail("typed await 2", e); } }
async function A126_2() { try { out("DataView await 2", new DataView(new ArrayBuffer(8)).setUint8(+a("1"),+(await b("2")))); } catch (e) { fail("DataView await 2", e); } }
async function A127_2() { try { out("f64 set await 2", (new Float64Array(4))[+a("1")]=+(await b("2"))); } catch (e) { fail("f64 set await 2", e); } }
async function A128_2() { try { out("path.join await 2", path.join(a("1"),(await b("2")),a("3"))); } catch (e) { fail("path.join await 2", e); } }
async function A128_3() { try { out("path.join await 3", path.join(a("1"),a("2"),(await b("3")))); } catch (e) { fail("path.join await 3", e); } }
async function A129_2() { try { out("path.join2 await 2", path.join(a("1"),(await b("2")))); } catch (e) { fail("path.join2 await 2", e); } }
async function A130_2() { try { out("path.resolve await 2", path.resolve("/",a("1"),(await b("2")))); } catch (e) { fail("path.resolve await 2", e); } }
async function A131_2() { try { out("path.relative await 2", path.relative(a("1"),(await b("2")))); } catch (e) { fail("path.relative await 2", e); } }
async function A132_2() { try { out("path.basename await 2", path.basename(a("1"),(await b("2")))); } catch (e) { fail("path.basename await 2", e); } }
async function A133_2() { try { out("path.win32 await 2", path.win32.join(a("1"),(await b("2")))); } catch (e) { fail("path.win32 await 2", e); } }
async function A134_2() { try { out("matchesGlob await 2", path.matchesGlob(a("1"),(await b("2")))); } catch (e) { fail("matchesGlob await 2", e); } }
async function A135_2() { try { out("existsSync await 2", fs.existsSync(a("1")+(await b("2")))); } catch (e) { fail("existsSync await 2", e); } }
async function A136_2() { try { out("writeFileSync await 2", fs.writeFileSync("/dev/null"+a("1").slice(9),(await b("2")))); } catch (e) { fail("writeFileSync await 2", e); } }
async function A137_2() { try { out("appendFileSync await 2", fs.appendFileSync("/dev/null"+a("1").slice(9),(await b("2")))); } catch (e) { fail("appendFileSync await 2", e); } }
async function A138_2() { try { out("util.format await 2", util.format(a("1"),(await b("2")))); } catch (e) { fail("util.format await 2", e); } }
async function A139_2() { try { out("util.inspect await 2", util.inspect(a("1"),obj((await b("2"))))); } catch (e) { fail("util.inspect await 2", e); } }
async function A140_2() { try { out("isDeepStrictEqual await 2", util.isDeepStrictEqual(a("1"),(await b("2")))); } catch (e) { fail("isDeepStrictEqual await 2", e); } }
async function A141_2() { try { out("createHash await 2", typeof crypto.createHash("sha256").update(a("1"),enc((await b("2"))))); } catch (e) { fail("createHash await 2", e); } }
async function A142_2() { try { out("createHmac await 2", typeof crypto.createHmac("sha256"+a("1").slice(9),(await b("2")))); } catch (e) { fail("createHmac await 2", e); } }
async function A143_2() { try { out("randomFillSync await 2", crypto.randomFillSync(buf(a("1")),+(await b("2"))*0).length); } catch (e) { fail("randomFillSync await 2", e); } }
async function A144_2() { try { out("structuredClone await 2", structuredClone(a("1"),obj((await b("2"))) as any)); } catch (e) { fail("structuredClone await 2", e); } }
async function A145_2() { try { out("nextTick await 2", process.nextTick(fn(a("1")),(await b("2")))); } catch (e) { fail("nextTick await 2", e); } }
async function A146_2() { try { out("setTimeout await 2", typeof clearTimeout(setTimeout(fn(a("1")),+(await b("2")),a("3")))); } catch (e) { fail("setTimeout await 2", e); } }
async function A146_3() { try { out("setTimeout await 3", typeof clearTimeout(setTimeout(fn(a("1")),+a("2"),(await b("3"))))); } catch (e) { fail("setTimeout await 3", e); } }
async function A147_2() { try { out("Atomics await 2", Atomics.add(new Int32Array(4),+a("1"),+(await b("2")))); } catch (e) { fail("Atomics await 2", e); } }
async function A148_2() { try { out("BigInt.asIntN await 2", BigInt.asIntN(+a("1"),BigInt((await b("2"))))); } catch (e) { fail("BigInt.asIntN await 2", e); } }
async function A149_2() { try { out("Intl await 2", typeof new Intl.NumberFormat("en"+a("1").slice(9),obj((await b("2"))))); } catch (e) { fail("Intl await 2", e); } }
async function A150_2() { try { out("encodeInto await 2", new TextEncoder().encodeInto(a("1"),u8((await b("2")))).read); } catch (e) { fail("encodeInto await 2", e); } }
async function A151_2() { try { out("TextDecoder await 2", new TextDecoder("utf-8"+a("1").slice(9),obj((await b("2")))).encoding); } catch (e) { fail("TextDecoder await 2", e); } }
async function A152_2() { try { out("template await 2", `${a("1")}${(await b("2"))}`); } catch (e) { fail("template await 2", e); } }
async function A153_2() { try { out("in await 2", (a("1") in obj((await b("2"))))); } catch (e) { fail("in await 2", e); } }
async function A154_2() { try { out("instanceof await 2", obj(a("1")) instanceof ctor((await b("2")))); } catch (e) { fail("instanceof await 2", e); } }
async function A155_2() { try { out("index await 2", obj(a("1"))[(await b("2"))]); } catch (e) { fail("index await 2", e); } }
async function A156_2() { try { out("index set await 2", obj(a("1"))[(await b("2"))]=a("3")); } catch (e) { fail("index set await 2", e); } }
async function A156_3() { try { out("index set await 3", obj(a("1"))[a("2")]=(await b("3"))); } catch (e) { fail("index set await 3", e); } }
async function A157_2() { try { out("index inc await 2", ++nobj(a("1"))[(await b("2"))]); } catch (e) { fail("index inc await 2", e); } }
async function A158_2() { try { out("compare await 2", a("1")<(await b("2"))); } catch (e) { fail("compare await 2", e); } }
async function A159_2() { try { out("comma array await 2", [a("1"),...mk((await b("2"))),a("3")].length); } catch (e) { fail("comma array await 2", e); } }
async function A159_3() { try { out("comma array await 3", [a("1"),...mk(a("2")),(await b("3"))].length); } catch (e) { fail("comma array await 3", e); } }
async function A160_2() { try { out("object await 2", Object.keys({[a("1")]:(await b("2")),...obj(a("3"))}).length); } catch (e) { fail("object await 2", e); } }
async function A160_3() { try { out("object await 3", Object.keys({[a("1")]:a("2"),...obj((await b("3")))}).length); } catch (e) { fail("object await 3", e); } }
async function A161_2() { try { out("new class await 2", typeof new K(a("1"),(await b("2")))); } catch (e) { fail("new class await 2", e); } }
async function A162_2() { try { out("static await 2", K.s(a("1"),(await b("2")))); } catch (e) { fail("static await 2", e); } }
async function A164_2() { try { out("Promise.then await 2", typeof Promise.resolve(a("1")).then(fn((await b("2"))),fn(a("3")))); } catch (e) { fail("Promise.then await 2", e); } }
async function A164_3() { try { out("Promise.then await 3", typeof Promise.resolve(a("1")).then(fn(a("2")),fn((await b("3"))))); } catch (e) { fail("Promise.then await 3", e); } }
async function A165_2() { try { out("addListener await 2", typeof new events.EventEmitter().on(a("1"),fn((await b("2"))))); } catch (e) { fail("addListener await 2", e); } }
async function A166_2() { try { out("emit await 2", new events.EventEmitter().emit(a("1"),(await b("2")),a("3"))); } catch (e) { fail("emit await 2", e); } }
async function A166_3() { try { out("emit await 3", new events.EventEmitter().emit(a("1"),a("2"),(await b("3")))); } catch (e) { fail("emit await 3", e); } }
async function A167_2() { try { out("u8 local await 2", U[+a("1")]=+(await b("2"))); } catch (e) { fail("u8 local await 2", e); } }
async function A168_2() { try { out("buf local await 2", BF.write(a("1"),+(await b("2"))*0)); } catch (e) { fail("buf local await 2", e); } }
async function A169_2() { try { out("buf fill local await 2", BF.fill(a("1"),+(await b("2")))===BF); } catch (e) { fail("buf fill local await 2", e); } }
async function A170_2() { try { out("arr local await 2", A.slice(+a("1")*0,+(await b("2"))*0).length); } catch (e) { fail("arr local await 2", e); } }
async function A171_2() { try { out("arr indexOf local await 2", N.indexOf(+a("1"),+(await b("2")))); } catch (e) { fail("arr indexOf local await 2", e); } }
async function A172_2() { try { out("str local await 2", S.slice(+a("1"),+(await b("2")))); } catch (e) { fail("str local await 2", e); } }
async function A173_2() { try { out("str replace local await 2", S.replace(a("1"),(await b("2")))); } catch (e) { fail("str replace local await 2", e); } }
async function A174_2() { try { out("usp local await 2", Q.set(a("1"),(await b("2")))); } catch (e) { fail("usp local await 2", e); } }
async function A175_2() { try { out("date local await 2", typeof T.setHours(+a("1"),+(await b("2")))); } catch (e) { fail("date local await 2", e); } }
async function A176_2() { try { out("map local get await 2", M.get(a("1"))===M.get((await b("2")))); } catch (e) { fail("map local get await 2", e); } }
async function A177_2() { try { out("var local await 2", (v=a("1"),v+(await b("2"))+v)); } catch (e) { fail("var local await 2", e); } }
async function A178_2() { try { out("strict eq fn await 2", assert.equal(a("1").length,(await b("2")).length)); } catch (e) { fail("strict eq fn await 2", e); } }
async function A179_2() { try { out("symbol await 2", typeof obj(a("1"))[Symbol.for((await b("2")))]); } catch (e) { fail("symbol await 2", e); } }
for (const f of [A0_2, A1_2, A2_2, A3_2, A4_2, A4_3, A5_2, A5_3, A6_2, A7_2, A7_3, A8_2, A8_3, A9_2, A10_2, A11_2, A12_2, A13_2, A14_2, A15_2, A16_2, A17_2, A18_2, A19_2, A20_2, A21_2, A21_3, A22_2, A23_2, A23_3, A24_2, A25_2, A26_2, A26_3, A27_2, A28_2, A29_2, A30_2, A31_2, A32_2, A33_2, A34_2, A35_2, A35_3, A36_2, A37_2, A38_2, A39_2, A40_2, A41_2, A42_2, A43_2, A44_2, A45_2, A46_2, A47_2, A48_2, A49_2, A50_2, A51_2, A52_2, A53_2, A54_2, A55_2, A56_2, A57_2, A58_2, A59_2, A60_2, A61_2, A62_2, A63_2, A63_3, A64_2, A65_2, A66_2, A67_2, A67_3, A68_2, A69_2, A70_2, A71_2, A72_2, A73_2, A74_2, A75_2, A76_2, A77_2, A78_2, A78_3, A79_2, A79_3, A80_2, A81_2, A81_3, A82_2, A83_2, A83_3, A84_2, A85_2, A86_2, A87_2, A88_2, A89_2, A89_3, A90_2, A90_3, A91_2, A91_3, A92_2, A93_2, A94_2, A95_2, A96_2, A96_3, A97_2, A97_3, A98_2, A98_3, A99_2, A99_3, A100_2, A101_2, A102_2, A103_2, A104_2, A105_2, A105_3, A106_2, A106_3, A107_2, A108_2, A108_3, A109_2, A109_3, A110_2, A111_2, A111_3, A112_2, A113_2, A114_2, A115_2, A115_3, A116_2, A117_2, A118_2, A119_2, A120_2, A121_2, A122_2, A122_3, A123_2, A124_2, A125_2, A126_2, A127_2, A128_2, A128_3, A129_2, A130_2, A131_2, A132_2, A133_2, A134_2, A135_2, A136_2, A137_2, A138_2, A139_2, A140_2, A141_2, A142_2, A143_2, A144_2, A145_2, A146_2, A146_3, A147_2, A148_2, A149_2, A150_2, A151_2, A152_2, A153_2, A154_2, A155_2, A156_2, A156_3, A157_2, A158_2, A159_2, A159_3, A160_2, A160_3, A161_2, A162_2, A164_2, A164_3, A165_2, A166_2, A166_3, A167_2, A168_2, A169_2, A170_2, A171_2, A172_2, A173_2, A174_2, A175_2, A176_2, A177_2, A178_2, A179_2]) await f();
function* Y0_2(): any { try { out("indexOf yield 2", ["x","1"].indexOf(a("1"),(yield a("2")))); } catch (e) { fail("indexOf yield 2", e); } }
function* Y1_2(): any { try { out("includes yield 2", ["x"].includes(a("1"),(yield a("2")))); } catch (e) { fail("includes yield 2", e); } }
function* Y2_2(): any { try { out("lastIndexOf yield 2", ["x"].lastIndexOf(a("1"),(yield a("2")))); } catch (e) { fail("lastIndexOf yield 2", e); } }
function* Y3_2(): any { try { out("slice yield 2", [1,2,3].slice(a("1"),(yield a("2")))); } catch (e) { fail("slice yield 2", e); } }
function* Y4_3(): any { try { out("splice yield 3", A.splice(a("1"),a("2"),(yield a("3")))); } catch (e) { fail("splice yield 3", e); } }
function* Y5_3(): any { try { out("toSpliced yield 3", [1,2,3].toSpliced(a("1"),a("2"),(yield a("3")))); } catch (e) { fail("toSpliced yield 3", e); } }
function* Y6_2(): any { try { out("with yield 2", [1,2,3].with(a("1"),(yield a("2")))); } catch (e) { fail("with yield 2", e); } }
function* Y7_3(): any { try { out("copyWithin yield 3", [1,2,3].copyWithin(a("1"),a("2"),(yield a("3")))); } catch (e) { fail("copyWithin yield 3", e); } }
function* Y8_3(): any { try { out("fill yield 3", [1,2,3].fill(a("1"),a("2"),(yield a("3")))); } catch (e) { fail("fill yield 3", e); } }
function* Y9_2(): any { try { out("push yield 2", A.push(a("1"),(yield a("2")))); } catch (e) { fail("push yield 2", e); } }
function* Y10_2(): any { try { out("unshift yield 2", A.unshift(a("1"),(yield a("2")))); } catch (e) { fail("unshift yield 2", e); } }
function* Y11_2(): any { try { out("concat yield 2", [1].concat(a("1"),(yield a("2")))); } catch (e) { fail("concat yield 2", e); } }
function* Y12_2(): any { try { out("map yield 2", [1].map(fn(a("1")),(yield a("2")))); } catch (e) { fail("map yield 2", e); } }
function* Y13_2(): any { try { out("reduce yield 2", [1].reduce(fn(a("1")),(yield a("2")))); } catch (e) { fail("reduce yield 2", e); } }
function* Y14_2(): any { try { out("reduceRight yield 2", [1].reduceRight(fn(a("1")),(yield a("2")))); } catch (e) { fail("reduceRight yield 2", e); } }
function* Y15_2(): any { try { out("find yield 2", [1].find(fn(a("1")),(yield a("2")))); } catch (e) { fail("find yield 2", e); } }
function* Y16_2(): any { try { out("at yield 2", mk(a("1")).at((yield a("2")))); } catch (e) { fail("at yield 2", e); } }
function* Y17_2(): any { try { out("join yield 2", mk(a("1")).join((yield a("2")))); } catch (e) { fail("join yield 2", e); } }
function* Y18_2(): any { try { out("sort yield 2", mk(a("1")).sort(fn((yield a("2"))))); } catch (e) { fail("sort yield 2", e); } }
function* Y19_2(): any { try { out("flatMap yield 2", mk(a("1")).flatMap(fn((yield a("2"))))); } catch (e) { fail("flatMap yield 2", e); } }
function* Y20_2(): any { try { out("forEach yield 2", mk(a("1")).forEach(fn((yield a("2"))))); } catch (e) { fail("forEach yield 2", e); } }
function* Y21_3(): any { try { out("Array.from yield 3", Array.from(mk(a("1")),fn(a("2")),(yield a("3")))); } catch (e) { fail("Array.from yield 3", e); } }
function* Y22_2(): any { try { out("Array.of yield 2", Array.of(a("1"),(yield a("2")))); } catch (e) { fail("Array.of yield 2", e); } }
function* Y23_3(): any { try { out("stringify yield 3", JSON.stringify(a("1"),a("2"),(yield a("3")))); } catch (e) { fail("stringify yield 3", e); } }
function* Y24_2(): any { try { out("stringify2 yield 2", JSON.stringify(a("1"),(yield a("2")))); } catch (e) { fail("stringify2 yield 2", e); } }
function* Y25_2(): any { try { out("parse yield 2", JSON.parse(String(a("1")),fn((yield a("2"))))); } catch (e) { fail("parse yield 2", e); } }
function* Y26_3(): any { try { out("replace yield 3", String(a("1")).replace(a("2"),(yield a("3")))); } catch (e) { fail("replace yield 3", e); } }
function* Y27_2(): any { try { out("replace re yield 2", "a1".replace(/1/,String(a("1"))+(yield a("2")))); } catch (e) { fail("replace re yield 2", e); } }
function* Y28_2(): any { try { out("replaceAll yield 2", "a1".replaceAll(a("1"),(yield a("2")))); } catch (e) { fail("replaceAll yield 2", e); } }
function* Y29_2(): any { try { out("replace re2 yield 2", S.replace(rx(a("1")),(yield a("2")))); } catch (e) { fail("replace re2 yield 2", e); } }
function* Y30_2(): any { try { out("split yield 2", "a1b".split(a("1"),(yield a("2")))); } catch (e) { fail("split yield 2", e); } }
function* Y31_2(): any { try { out("match yield 2", str(a("1")).match(rx((yield a("2"))))); } catch (e) { fail("match yield 2", e); } }
function* Y32_2(): any { try { out("matchAll yield 2", [...str(a("1")).matchAll(rx((yield a("2"))))].length); } catch (e) { fail("matchAll yield 2", e); } }
function* Y33_2(): any { try { out("substring yield 2", "abcdef".substring(a("1"),(yield a("2")))); } catch (e) { fail("substring yield 2", e); } }
function* Y34_2(): any { try { out("substr yield 2", "abcdef".substr(a("1"),(yield a("2")))); } catch (e) { fail("substr yield 2", e); } }
function* Y35_3(): any { try { out("str slice yield 3", str(a("1")).slice(a("2"),(yield a("3")))); } catch (e) { fail("str slice yield 3", e); } }
function* Y36_2(): any { try { out("padStart yield 2", "a".padStart(a("1"),(yield a("2")))); } catch (e) { fail("padStart yield 2", e); } }
function* Y37_2(): any { try { out("padEnd yield 2", "a".padEnd(a("1"),(yield a("2")))); } catch (e) { fail("padEnd yield 2", e); } }
function* Y38_2(): any { try { out("str indexOf yield 2", "a1".indexOf(a("1"),(yield a("2")))); } catch (e) { fail("str indexOf yield 2", e); } }
function* Y39_2(): any { try { out("startsWith yield 2", "a1".startsWith(a("1"),(yield a("2")))); } catch (e) { fail("startsWith yield 2", e); } }
function* Y40_2(): any { try { out("endsWith yield 2", "a1".endsWith(a("1"),(yield a("2")))); } catch (e) { fail("endsWith yield 2", e); } }
function* Y41_2(): any { try { out("str includes yield 2", "a1".includes(a("1"),(yield a("2")))); } catch (e) { fail("str includes yield 2", e); } }
function* Y42_2(): any { try { out("charAt yield 2", str(a("1")).charAt((yield a("2")))); } catch (e) { fail("charAt yield 2", e); } }
function* Y43_2(): any { try { out("codePointAt yield 2", str(a("1")).codePointAt((yield a("2")))); } catch (e) { fail("codePointAt yield 2", e); } }
function* Y44_2(): any { try { out("localeCompare yield 2", str(a("1")).localeCompare((yield a("2")))); } catch (e) { fail("localeCompare yield 2", e); } }
function* Y45_2(): any { try { out("fromCharCode yield 2", String.fromCharCode(a("1"),(yield a("2")))); } catch (e) { fail("fromCharCode yield 2", e); } }
function* Y46_2(): any { try { out("fromCodePoint yield 2", String.fromCodePoint(+a("1"),+(yield a("2")))); } catch (e) { fail("fromCodePoint yield 2", e); } }
function* Y47_2(): any { try { out("raw yield 2", String.raw({raw:["a","b","c"]} as any,a("1"),(yield a("2")))); } catch (e) { fail("raw yield 2", e); } }
function* Y48_2(): any { try { out("str concat yield 2", "a".concat(a("1"),(yield a("2")))); } catch (e) { fail("str concat yield 2", e); } }
function* Y49_2(): any { try { out("parseInt yield 2", parseInt(a("1"),(yield a("2")))); } catch (e) { fail("parseInt yield 2", e); } }
function* Y50_2(): any { try { out("Number.parseInt yield 2", Number.parseInt(a("1"),(yield a("2")))); } catch (e) { fail("Number.parseInt yield 2", e); } }
function* Y51_2(): any { try { out("toFixed yield 2", num(a("1")).toFixed((yield a("2")))); } catch (e) { fail("toFixed yield 2", e); } }
function* Y52_2(): any { try { out("num toString yield 2", num(a("1")).toString((yield a("2")))); } catch (e) { fail("num toString yield 2", e); } }
function* Y53_2(): any { try { out("pow yield 2", Math.pow(a("1"),(yield a("2")))); } catch (e) { fail("pow yield 2", e); } }
function* Y54_2(): any { try { out("** yield 2", (+a("1"))**(+(yield a("2")))); } catch (e) { fail("** yield 2", e); } }
function* Y55_2(): any { try { out("imul yield 2", Math.imul(a("1"),(yield a("2")))); } catch (e) { fail("imul yield 2", e); } }
function* Y56_2(): any { try { out("atan2 yield 2", Math.atan2(a("1"),(yield a("2")))); } catch (e) { fail("atan2 yield 2", e); } }
function* Y57_2(): any { try { out("max yield 2", Math.max(a("1"),(yield a("2")))); } catch (e) { fail("max yield 2", e); } }
function* Y58_2(): any { try { out("hypot yield 2", Math.hypot(a("1"),(yield a("2")))); } catch (e) { fail("hypot yield 2", e); } }
function* Y59_2(): any { try { out("Object.is yield 2", Object.is(a("1"),(yield a("2")))); } catch (e) { fail("Object.is yield 2", e); } }
function* Y60_2(): any { try { out("hasOwn yield 2", Object.hasOwn(obj(a("1")),(yield a("2")))); } catch (e) { fail("hasOwn yield 2", e); } }
function* Y61_2(): any { try { out("hasOwnProperty yield 2", obj(a("1")).hasOwnProperty((yield a("2")))); } catch (e) { fail("hasOwnProperty yield 2", e); } }
function* Y62_2(): any { try { out("setPrototypeOf yield 2", typeof Object.setPrototypeOf(obj(a("1")),obj((yield a("2"))))); } catch (e) { fail("setPrototypeOf yield 2", e); } }
function* Y63_3(): any { try { out("defineProperty yield 3", typeof Object.defineProperty(obj(a("1")),a("2"),{value:(yield a("3"))})); } catch (e) { fail("defineProperty yield 3", e); } }
function* Y64_2(): any { try { out("defineProperties yield 2", typeof Object.defineProperties(obj(a("1")),obj2((yield a("2"))))); } catch (e) { fail("defineProperties yield 2", e); } }
function* Y65_2(): any { try { out("getOwnPropertyDescriptor yield 2", typeof Object.getOwnPropertyDescriptor(obj(a("1")),(yield a("2")))); } catch (e) { fail("getOwnPropertyDescriptor yield 2", e); } }
function* Y66_2(): any { try { out("create yield 2", typeof Object.create(obj(a("1")),obj2((yield a("2"))))); } catch (e) { fail("create yield 2", e); } }
function* Y67_3(): any { try { out("assign yield 3", typeof Object.assign(obj(a("1")),obj(a("2")),(yield a("3")))); } catch (e) { fail("assign yield 3", e); } }
function* Y68_2(): any { try { out("groupBy yield 2", typeof Object.groupBy(mk(a("1")),fn((yield a("2"))))); } catch (e) { fail("groupBy yield 2", e); } }
function* Y69_2(): any { try { out("Map.groupBy yield 2", Map.groupBy(mk(a("1")),fn((yield a("2")))).size); } catch (e) { fail("Map.groupBy yield 2", e); } }
function* Y70_2(): any { try { out("map.set yield 2", M.set(a("1"),(yield a("2"))).size); } catch (e) { fail("map.set yield 2", e); } }
function* Y71_2(): any { try { out("map get yield 2", map(a("1")).get((yield a("2")))); } catch (e) { fail("map get yield 2", e); } }
function* Y72_2(): any { try { out("map has yield 2", map(a("1")).has((yield a("2")))); } catch (e) { fail("map has yield 2", e); } }
function* Y73_2(): any { try { out("map delete yield 2", map(a("1")).delete((yield a("2")))); } catch (e) { fail("map delete yield 2", e); } }
function* Y74_2(): any { try { out("set has yield 2", set(a("1")).has((yield a("2")))); } catch (e) { fail("set has yield 2", e); } }
function* Y75_2(): any { try { out("set add yield 2", set(a("1")).add((yield a("2"))).size); } catch (e) { fail("set add yield 2", e); } }
function* Y76_2(): any { try { out("set delete yield 2", set(a("1")).delete((yield a("2")))); } catch (e) { fail("set delete yield 2", e); } }
function* Y77_2(): any { try { out("weakmap yield 2", typeof new WeakMap().set(obj(a("1")),(yield a("2")))); } catch (e) { fail("weakmap yield 2", e); } }
function* Y78_3(): any { try { out("Reflect.get yield 3", Reflect.get(obj(a("1")),a("2"),(yield a("3")))); } catch (e) { fail("Reflect.get yield 3", e); } }
function* Y79_3(): any { try { out("Reflect.set yield 3", Reflect.set(obj(a("1")),a("2"),(yield a("3")))); } catch (e) { fail("Reflect.set yield 3", e); } }
function* Y80_2(): any { try { out("Reflect.has yield 2", Reflect.has(obj(a("1")),(yield a("2")))); } catch (e) { fail("Reflect.has yield 2", e); } }
function* Y81_3(): any { try { out("Reflect.apply yield 3", Reflect.apply(fn(a("1")),a("2"),mk((yield a("3"))))); } catch (e) { fail("Reflect.apply yield 3", e); } }
function* Y82_2(): any { try { out("Reflect.construct yield 2", typeof Reflect.construct(ctor(a("1")),mk((yield a("2"))))); } catch (e) { fail("Reflect.construct yield 2", e); } }
function* Y83_3(): any { try { out("Reflect.defineProperty yield 3", Reflect.defineProperty(obj(a("1")),a("2"),obj2((yield a("3"))))); } catch (e) { fail("Reflect.defineProperty yield 3", e); } }
function* Y84_2(): any { try { out("Reflect.deleteProperty yield 2", Reflect.deleteProperty(obj(a("1")),(yield a("2")))); } catch (e) { fail("Reflect.deleteProperty yield 2", e); } }
function* Y85_2(): any { try { out("Reflect.gOPD yield 2", typeof Reflect.getOwnPropertyDescriptor(obj(a("1")),(yield a("2")))); } catch (e) { fail("Reflect.gOPD yield 2", e); } }
function* Y86_2(): any { try { out("Reflect.setProto yield 2", Reflect.setPrototypeOf(obj(a("1")),obj((yield a("2"))))); } catch (e) { fail("Reflect.setProto yield 2", e); } }
function* Y87_2(): any { try { out("Proxy yield 2", typeof new Proxy(obj(a("1")),obj2((yield a("2"))))); } catch (e) { fail("Proxy yield 2", e); } }
function* Y88_2(): any { try { out("Proxy.revocable yield 2", typeof Proxy.revocable(obj(a("1")),obj2((yield a("2"))))); } catch (e) { fail("Proxy.revocable yield 2", e); } }
function* Y89_3(): any { try { out("fn call yield 3", fn(a("1")).call(a("2"),(yield a("3")))); } catch (e) { fail("fn call yield 3", e); } }
function* Y90_3(): any { try { out("fn apply yield 3", fn(a("1")).apply(a("2"),mk((yield a("3"))))); } catch (e) { fail("fn apply yield 3", e); } }
function* Y91_3(): any { try { out("fn bind yield 3", typeof fn(a("1")).bind(a("2"),(yield a("3")))); } catch (e) { fail("fn bind yield 3", e); } }
function* Y92_2(): any { try { out("RegExp yield 2", String(new RegExp(a("1"),"g"+(yield a("2")).slice(9)))); } catch (e) { fail("RegExp yield 2", e); } }
function* Y93_2(): any { try { out("RegExp call yield 2", String(RegExp(a("1"),""+(yield a("2")).slice(9)))); } catch (e) { fail("RegExp call yield 2", e); } }
function* Y94_2(): any { try { out("re exec yield 2", rx(a("1")).exec((yield a("2")))?.[0]); } catch (e) { fail("re exec yield 2", e); } }
function* Y95_2(): any { try { out("re test yield 2", rx(a("1")).test((yield a("2")))); } catch (e) { fail("re test yield 2", e); } }
function* Y96_3(): any { try { out("Date yield 3", typeof new Date(a("1") as any,a("2") as any,(yield a("3")) as any)); } catch (e) { fail("Date yield 3", e); } }
function* Y97_3(): any { try { out("Date.UTC yield 3", Date.UTC(+a("1"),+a("2"),+(yield a("3")))); } catch (e) { fail("Date.UTC yield 3", e); } }
function* Y98_3(): any { try { out("setHours yield 3", typeof date(a("1")).setHours(+a("2"),+(yield a("3")))); } catch (e) { fail("setHours yield 3", e); } }
function* Y99_3(): any { try { out("setFullYear yield 3", typeof date(a("1")).setFullYear(+a("2"),+(yield a("3")))); } catch (e) { fail("setFullYear yield 3", e); } }
function* Y100_2(): any { try { out("Error yield 2", new Error(a("1"),{cause:(yield a("2"))}).cause); } catch (e) { fail("Error yield 2", e); } }
function* Y101_2(): any { try { out("AggregateError yield 2", new AggregateError(mk(a("1")),(yield a("2"))).message); } catch (e) { fail("AggregateError yield 2", e); } }
function* Y102_2(): any { try { out("TypeError yield 2", new TypeError(a("1"),obj((yield a("2")))).message); } catch (e) { fail("TypeError yield 2", e); } }
function* Y103_2(): any { try { out("URL yield 2", new URL(a("1"),"http://a/"+(yield a("2"))).href); } catch (e) { fail("URL yield 2", e); } }
function* Y104_2(): any { try { out("URL.canParse yield 2", URL.canParse(a("1"),"http://a/"+(yield a("2")))); } catch (e) { fail("URL.canParse yield 2", e); } }
function* Y105_3(): any { try { out("usp set yield 3", usp(a("1")).set(a("2"),(yield a("3")))); } catch (e) { fail("usp set yield 3", e); } }
function* Y106_3(): any { try { out("usp append yield 3", usp(a("1")).append(a("2"),(yield a("3")))); } catch (e) { fail("usp append yield 3", e); } }
function* Y107_2(): any { try { out("usp get yield 2", usp(a("1")).get((yield a("2")))); } catch (e) { fail("usp get yield 2", e); } }
function* Y108_3(): any { try { out("usp has yield 3", usp(a("1")).has(a("2"),(yield a("3")))); } catch (e) { fail("usp has yield 3", e); } }
function* Y109_3(): any { try { out("usp delete yield 3", usp(a("1")).delete(a("2"),(yield a("3")))); } catch (e) { fail("usp delete yield 3", e); } }
function* Y110_2(): any { try { out("Buffer.from yield 2", Buffer.from(a("1"),enc((yield a("2")))).length); } catch (e) { fail("Buffer.from yield 2", e); } }
function* Y111_3(): any { try { out("Buffer.alloc yield 3", Buffer.alloc(+a("1"),a("2"),enc((yield a("3")))).length); } catch (e) { fail("Buffer.alloc yield 3", e); } }
function* Y112_2(): any { try { out("byteLength yield 2", Buffer.byteLength(a("1"),enc((yield a("2"))))); } catch (e) { fail("byteLength yield 2", e); } }
function* Y113_2(): any { try { out("Buffer.concat yield 2", Buffer.concat([buf(a("1"))],+(yield a("2"))).length); } catch (e) { fail("Buffer.concat yield 2", e); } }
function* Y114_2(): any { try { out("buf toString yield 2", buf(a("1")).toString(enc((yield a("2")))).length); } catch (e) { fail("buf toString yield 2", e); } }
function* Y115_3(): any { try { out("buf slice yield 3", buf(a("1")).slice(+a("2"),+(yield a("3"))).length); } catch (e) { fail("buf slice yield 3", e); } }
function* Y116_2(): any { try { out("buf fill yield 2", buf(a("1")).fill((yield a("2"))).length); } catch (e) { fail("buf fill yield 2", e); } }
function* Y117_2(): any { try { out("buf write yield 2", buf(a("1")).write((yield a("2")),0)); } catch (e) { fail("buf write yield 2", e); } }
function* Y118_2(): any { try { out("buf copy yield 2", buf(a("1")).copy(buf((yield a("2"))),0)); } catch (e) { fail("buf copy yield 2", e); } }
function* Y119_2(): any { try { out("buf equals yield 2", buf(a("1")).equals(buf((yield a("2"))))); } catch (e) { fail("buf equals yield 2", e); } }
function* Y120_2(): any { try { out("buf index yield 2", buf(a("1"))[+(yield a("2"))]); } catch (e) { fail("buf index yield 2", e); } }
function* Y121_2(): any { try { out("Buffer.compare yield 2", Buffer.compare(buf(a("1")),buf((yield a("2"))))); } catch (e) { fail("Buffer.compare yield 2", e); } }
function* Y122_3(): any { try { out("u8 set yield 3", u8(a("1"))[+a("2")]=+(yield a("3"))); } catch (e) { fail("u8 set yield 3", e); } }
function* Y123_2(): any { try { out("u8 get yield 2", u8(a("1"))[+(yield a("2"))]); } catch (e) { fail("u8 get yield 2", e); } }
function* Y124_2(): any { try { out("u8 fill yield 2", u8(a("1")).fill(+(yield a("2"))).length); } catch (e) { fail("u8 fill yield 2", e); } }
function* Y125_2(): any { try { out("typed yield 2", new Uint8Array(new ArrayBuffer(8),+a("1"),+(yield a("2"))).length); } catch (e) { fail("typed yield 2", e); } }
function* Y126_2(): any { try { out("DataView yield 2", new DataView(new ArrayBuffer(8)).setUint8(+a("1"),+(yield a("2")))); } catch (e) { fail("DataView yield 2", e); } }
function* Y127_2(): any { try { out("f64 set yield 2", (new Float64Array(4))[+a("1")]=+(yield a("2"))); } catch (e) { fail("f64 set yield 2", e); } }
function* Y128_3(): any { try { out("path.join yield 3", path.join(a("1"),a("2"),(yield a("3")))); } catch (e) { fail("path.join yield 3", e); } }
function* Y129_2(): any { try { out("path.join2 yield 2", path.join(a("1"),(yield a("2")))); } catch (e) { fail("path.join2 yield 2", e); } }
function* Y130_2(): any { try { out("path.resolve yield 2", path.resolve("/",a("1"),(yield a("2")))); } catch (e) { fail("path.resolve yield 2", e); } }
function* Y131_2(): any { try { out("path.relative yield 2", path.relative(a("1"),(yield a("2")))); } catch (e) { fail("path.relative yield 2", e); } }
function* Y132_2(): any { try { out("path.basename yield 2", path.basename(a("1"),(yield a("2")))); } catch (e) { fail("path.basename yield 2", e); } }
function* Y133_2(): any { try { out("path.win32 yield 2", path.win32.join(a("1"),(yield a("2")))); } catch (e) { fail("path.win32 yield 2", e); } }
function* Y134_2(): any { try { out("matchesGlob yield 2", path.matchesGlob(a("1"),(yield a("2")))); } catch (e) { fail("matchesGlob yield 2", e); } }
function* Y135_2(): any { try { out("existsSync yield 2", fs.existsSync(a("1")+(yield a("2")))); } catch (e) { fail("existsSync yield 2", e); } }
function* Y136_2(): any { try { out("writeFileSync yield 2", fs.writeFileSync("/dev/null"+a("1").slice(9),(yield a("2")))); } catch (e) { fail("writeFileSync yield 2", e); } }
function* Y137_2(): any { try { out("appendFileSync yield 2", fs.appendFileSync("/dev/null"+a("1").slice(9),(yield a("2")))); } catch (e) { fail("appendFileSync yield 2", e); } }
function* Y138_2(): any { try { out("util.format yield 2", util.format(a("1"),(yield a("2")))); } catch (e) { fail("util.format yield 2", e); } }
function* Y139_2(): any { try { out("util.inspect yield 2", util.inspect(a("1"),obj((yield a("2"))))); } catch (e) { fail("util.inspect yield 2", e); } }
function* Y140_2(): any { try { out("isDeepStrictEqual yield 2", util.isDeepStrictEqual(a("1"),(yield a("2")))); } catch (e) { fail("isDeepStrictEqual yield 2", e); } }
function* Y141_2(): any { try { out("createHash yield 2", typeof crypto.createHash("sha256").update(a("1"),enc((yield a("2"))))); } catch (e) { fail("createHash yield 2", e); } }
function* Y142_2(): any { try { out("createHmac yield 2", typeof crypto.createHmac("sha256"+a("1").slice(9),(yield a("2")))); } catch (e) { fail("createHmac yield 2", e); } }
function* Y143_2(): any { try { out("randomFillSync yield 2", crypto.randomFillSync(buf(a("1")),+(yield a("2"))*0).length); } catch (e) { fail("randomFillSync yield 2", e); } }
function* Y144_2(): any { try { out("structuredClone yield 2", structuredClone(a("1"),obj((yield a("2"))) as any)); } catch (e) { fail("structuredClone yield 2", e); } }
function* Y145_2(): any { try { out("nextTick yield 2", process.nextTick(fn(a("1")),(yield a("2")))); } catch (e) { fail("nextTick yield 2", e); } }
function* Y146_3(): any { try { out("setTimeout yield 3", typeof clearTimeout(setTimeout(fn(a("1")),+a("2"),(yield a("3"))))); } catch (e) { fail("setTimeout yield 3", e); } }
function* Y147_2(): any { try { out("Atomics yield 2", Atomics.add(new Int32Array(4),+a("1"),+(yield a("2")))); } catch (e) { fail("Atomics yield 2", e); } }
function* Y148_2(): any { try { out("BigInt.asIntN yield 2", BigInt.asIntN(+a("1"),BigInt((yield a("2"))))); } catch (e) { fail("BigInt.asIntN yield 2", e); } }
function* Y149_2(): any { try { out("Intl yield 2", typeof new Intl.NumberFormat("en"+a("1").slice(9),obj((yield a("2"))))); } catch (e) { fail("Intl yield 2", e); } }
function* Y150_2(): any { try { out("encodeInto yield 2", new TextEncoder().encodeInto(a("1"),u8((yield a("2")))).read); } catch (e) { fail("encodeInto yield 2", e); } }
function* Y151_2(): any { try { out("TextDecoder yield 2", new TextDecoder("utf-8"+a("1").slice(9),obj((yield a("2")))).encoding); } catch (e) { fail("TextDecoder yield 2", e); } }
function* Y152_2(): any { try { out("template yield 2", `${a("1")}${(yield a("2"))}`); } catch (e) { fail("template yield 2", e); } }
function* Y153_2(): any { try { out("in yield 2", (a("1") in obj((yield a("2"))))); } catch (e) { fail("in yield 2", e); } }
function* Y154_2(): any { try { out("instanceof yield 2", obj(a("1")) instanceof ctor((yield a("2")))); } catch (e) { fail("instanceof yield 2", e); } }
function* Y155_2(): any { try { out("index yield 2", obj(a("1"))[(yield a("2"))]); } catch (e) { fail("index yield 2", e); } }
function* Y156_3(): any { try { out("index set yield 3", obj(a("1"))[a("2")]=(yield a("3"))); } catch (e) { fail("index set yield 3", e); } }
function* Y157_2(): any { try { out("index inc yield 2", ++nobj(a("1"))[(yield a("2"))]); } catch (e) { fail("index inc yield 2", e); } }
function* Y158_2(): any { try { out("compare yield 2", a("1")<(yield a("2"))); } catch (e) { fail("compare yield 2", e); } }
function* Y159_3(): any { try { out("comma array yield 3", [a("1"),...mk(a("2")),(yield a("3"))].length); } catch (e) { fail("comma array yield 3", e); } }
function* Y160_3(): any { try { out("object yield 3", Object.keys({[a("1")]:a("2"),...obj((yield a("3")))}).length); } catch (e) { fail("object yield 3", e); } }
function* Y161_2(): any { try { out("new class yield 2", typeof new K(a("1"),(yield a("2")))); } catch (e) { fail("new class yield 2", e); } }
function* Y162_2(): any { try { out("static yield 2", K.s(a("1"),(yield a("2")))); } catch (e) { fail("static yield 2", e); } }
function* Y164_3(): any { try { out("Promise.then yield 3", typeof Promise.resolve(a("1")).then(fn(a("2")),fn((yield a("3"))))); } catch (e) { fail("Promise.then yield 3", e); } }
function* Y165_2(): any { try { out("addListener yield 2", typeof new events.EventEmitter().on(a("1"),fn((yield a("2"))))); } catch (e) { fail("addListener yield 2", e); } }
function* Y166_3(): any { try { out("emit yield 3", new events.EventEmitter().emit(a("1"),a("2"),(yield a("3")))); } catch (e) { fail("emit yield 3", e); } }
function* Y167_2(): any { try { out("u8 local yield 2", U[+a("1")]=+(yield a("2"))); } catch (e) { fail("u8 local yield 2", e); } }
function* Y168_2(): any { try { out("buf local yield 2", BF.write(a("1"),+(yield a("2"))*0)); } catch (e) { fail("buf local yield 2", e); } }
function* Y169_2(): any { try { out("buf fill local yield 2", BF.fill(a("1"),+(yield a("2")))===BF); } catch (e) { fail("buf fill local yield 2", e); } }
function* Y170_2(): any { try { out("arr local yield 2", A.slice(+a("1")*0,+(yield a("2"))*0).length); } catch (e) { fail("arr local yield 2", e); } }
function* Y171_2(): any { try { out("arr indexOf local yield 2", N.indexOf(+a("1"),+(yield a("2")))); } catch (e) { fail("arr indexOf local yield 2", e); } }
function* Y172_2(): any { try { out("str local yield 2", S.slice(+a("1"),+(yield a("2")))); } catch (e) { fail("str local yield 2", e); } }
function* Y173_2(): any { try { out("str replace local yield 2", S.replace(a("1"),(yield a("2")))); } catch (e) { fail("str replace local yield 2", e); } }
function* Y174_2(): any { try { out("usp local yield 2", Q.set(a("1"),(yield a("2")))); } catch (e) { fail("usp local yield 2", e); } }
function* Y175_2(): any { try { out("date local yield 2", typeof T.setHours(+a("1"),+(yield a("2")))); } catch (e) { fail("date local yield 2", e); } }
function* Y176_2(): any { try { out("map local get yield 2", M.get(a("1"))===M.get((yield a("2")))); } catch (e) { fail("map local get yield 2", e); } }
function* Y177_2(): any { try { out("var local yield 2", (v=a("1"),v+(yield a("2"))+v)); } catch (e) { fail("var local yield 2", e); } }
function* Y178_2(): any { try { out("strict eq fn yield 2", assert.equal(a("1").length,(yield a("2")).length)); } catch (e) { fail("strict eq fn yield 2", e); } }
function* Y179_2(): any { try { out("symbol yield 2", typeof obj(a("1"))[Symbol.for((yield a("2")))]); } catch (e) { fail("symbol yield 2", e); } }
for (const f of [Y0_2, Y1_2, Y2_2, Y3_2, Y4_3, Y5_3, Y6_2, Y7_3, Y8_3, Y9_2, Y10_2, Y11_2, Y12_2, Y13_2, Y14_2, Y15_2, Y16_2, Y17_2, Y18_2, Y19_2, Y20_2, Y21_3, Y22_2, Y23_3, Y24_2, Y25_2, Y26_3, Y27_2, Y28_2, Y29_2, Y30_2, Y31_2, Y32_2, Y33_2, Y34_2, Y35_3, Y36_2, Y37_2, Y38_2, Y39_2, Y40_2, Y41_2, Y42_2, Y43_2, Y44_2, Y45_2, Y46_2, Y47_2, Y48_2, Y49_2, Y50_2, Y51_2, Y52_2, Y53_2, Y54_2, Y55_2, Y56_2, Y57_2, Y58_2, Y59_2, Y60_2, Y61_2, Y62_2, Y63_3, Y64_2, Y65_2, Y66_2, Y67_3, Y68_2, Y69_2, Y70_2, Y71_2, Y72_2, Y73_2, Y74_2, Y75_2, Y76_2, Y77_2, Y78_3, Y79_3, Y80_2, Y81_3, Y82_2, Y83_3, Y84_2, Y85_2, Y86_2, Y87_2, Y88_2, Y89_3, Y90_3, Y91_3, Y92_2, Y93_2, Y94_2, Y95_2, Y96_3, Y97_3, Y98_3, Y99_3, Y100_2, Y101_2, Y102_2, Y103_2, Y104_2, Y105_3, Y106_3, Y107_2, Y108_3, Y109_3, Y110_2, Y111_3, Y112_2, Y113_2, Y114_2, Y115_3, Y116_2, Y117_2, Y118_2, Y119_2, Y120_2, Y121_2, Y122_3, Y123_2, Y124_2, Y125_2, Y126_2, Y127_2, Y128_3, Y129_2, Y130_2, Y131_2, Y132_2, Y133_2, Y134_2, Y135_2, Y136_2, Y137_2, Y138_2, Y139_2, Y140_2, Y141_2, Y142_2, Y143_2, Y144_2, Y145_2, Y146_3, Y147_2, Y148_2, Y149_2, Y150_2, Y151_2, Y152_2, Y153_2, Y154_2, Y155_2, Y156_3, Y157_2, Y158_2, Y159_3, Y160_3, Y161_2, Y162_2, Y164_3, Y165_2, Y166_3, Y167_2, Y168_2, Y169_2, Y170_2, Y171_2, Y172_2, Y173_2, Y174_2, Y175_2, Y176_2, Y177_2, Y178_2, Y179_2]) { const g = f(); let s = g.next(); while (!s.done) s = g.next(s.value); }
