// Two modules import each other: the module of the parent constructs classes
// of the other module that extend it, and their own constructor runs.
import { Own, Below, Bare, Far, Returns } from "./fixtures/circular_constructor/child.ts";
import { Parent, User, arrows, own, kept, localBelow, localCtor, localTwo, log } from "./fixtures/circular_constructor/parent.ts";
// The initializers and constructors sorted: how often each ran.
const go = (n: string, f: () => any) => { log.length = 0; try { const o = f(); console.log(n, o.constructor.name, JSON.stringify(o), o.q?.(), o.o?.(), log.slice().sort().join()); } catch (e: any) { console.log(n, e.name, e.message, log.slice().sort().join()); } };
for (let i = 0; i < 3; i++) {
  go("method", () => new Parent().make()); go("method below", () => new Parent().makeBelow()); go("static", () => Parent.make());
  go("other class", () => new User().own()); go("other class below", () => new User().below());
  for (const [n, f] of Object.entries(arrows)) go("arrow " + n, f);
  go("function", own); go("kept", kept);
  go("local below", localBelow); go("local constructor", localCtor); go("local two", localTwo);
  go("here", () => new Own(i)); go("here below", () => new Below(i)); go("here bare", () => new Bare(i)); go("here far", () => new Far(i)); go("here returns", () => new Returns(i));
}
