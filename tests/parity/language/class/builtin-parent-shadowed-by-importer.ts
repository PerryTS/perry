// Each imported class extends a builtin that this module declares a class of the same name as.
// The local class is not its parent and changes nothing about its instances.
import { Bag, Buf, Dict, Err, Later, List, Own, Pattern } from "./fixtures/builtin_parent_name_collision/bare.ts";

class Array { who() { return "local"; } }
class Set { q = 1; }
class Map { q = 2; }
class Error { q = 3; }
class Uint8Array { q = 4; }
class Promise { q = 5; }
class RegExp { q = 6; }

const list: any = new List();
console.log(list.length);
list.push(1, 2);
console.log(list.length, list[0], list[1], list.sum(), list instanceof Array, new Array().who());
const own: any = new Own(3);
own.push(4);
console.log(own.length, own[1], own.tag, own.q);
class Longer extends List { extra = 1; }
const longer: any = new Longer();
longer.push(5);
console.log(longer.length, longer[0], longer.sum(), longer.extra, longer instanceof List);
class Bigger extends Bag { extra = 2; }
for (const bag of [new Bag([1, 2]), new Bigger([1, 2])] as any[]) console.log(bag.size, bag.has(1), bag.n, bag.q, bag.extra, bag instanceof Set);
const dict: any = new Dict([["a", 1]]);
console.log(dict.get("a"), dict.size, dict.q, dict instanceof Map);
const err: any = new Err("m");
console.log(err.message, err.code, err.q, String(err), err instanceof Error);
const buf: any = new Buf(3);
console.log(buf.length, buf[0], buf.q, buf instanceof Uint8Array);
const pattern: any = new Pattern("a+", "g");
console.log(pattern.test("caat"), pattern.source, pattern.q, pattern instanceof RegExp);
const later: any = new Later((resolve: any) => resolve(4));
later.then((v: any) => console.log(v, later.q, later instanceof Promise));
