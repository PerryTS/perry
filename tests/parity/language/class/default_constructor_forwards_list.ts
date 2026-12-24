// A subclass without a constructor whose parent takes a list: made in one of
// its own methods, it is constructed through its own default constructor.
const log: string[] = [];
const mark = (s: string) => { log.push(s); return s; };
class Rest { a: any; root = mark("root"); #p = mark("private"); constructor(...r: any[]) { this.a = r; } get p() { return this.#p; } }
class RestChild extends Rest { own = mark("own"); again(...x: any[]) { return new RestChild(...x); } two() { return new RestChild(3, "x"); } none() { return new RestChild(); } }
const r = new RestChild(1);
for (const c of [r, r.two(), r.none(), r.again(1, 2, 3), r.two().two()]) console.log("rest", JSON.stringify(c.a), c.root, c.p, c.own);
console.log(log.join());

class Args { n: any; all: any; first: any; constructor(p: any, q?: any) { this.n = arguments.length; this.all = [...arguments].join(); this.first = p; } }
class ArgsChild extends Args { one() { return new ArgsChild(3); } three() { return new (ArgsChild as any)(3, 4, 5); } }
const a = new ArgsChild(1);
for (const c of [a, a.one(), a.three(), a.one().three()]) console.log("arguments", c.n, c.all, c.first);

class Mixed { v: any; constructor(p: any, q: any = "d", ...r: any[]) { this.v = [p, q, r]; } }
class Between extends Mixed {}
class MixedChild extends Between { make(...x: any[]) { return [new MixedChild(1), new MixedChild(1, 2), new MixedChild(1, undefined, 3, 4)]; } }
for (const c of new MixedChild(0, 0).make()) console.log("mixed", JSON.stringify(c.v), c instanceof Between);

class Plain { v: any; constructor(p: any, q: any = 7) { this.v = [p, q]; } }
class PlainChild extends Plain { make() { return new PlainChild([1, 2]); } }
console.log("plain", JSON.stringify(new PlainChild(0).make().v));

class List extends Array<any> {} class ListChild extends List { make() { return new ListChild(1, 2, 3); } }
console.log("native", new ListChild().make().length);

// A parent body of more than eight statements is shared, not copied.
class Long { v: any; constructor(p: any, ...r: any[]) { let n = 0; n += 1; n += 2; n += 3; n += 4; n += 5; n += 6; n += 7; this.v = [p, r, n]; } }
class LongChild extends Long { own = mark("long"); make() { return [new LongChild(1), new LongChild(1, 2, [3])]; } }
for (const c of new LongChild(0, 0).make()) console.log("long", JSON.stringify(c.v), c.own);
