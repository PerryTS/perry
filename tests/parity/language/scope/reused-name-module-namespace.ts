// A variable named as a module, or as an alias of a part of one, is the
// variable: its members are called with all the arguments written.
import path from "node:path";
import util from "node:util";

const count = (name: string) => (...args: unknown[]) => `${name}(${args.length})`;
const own: any = {
  join: count("join"), deref: count("deref"), register: count("register"), unregister: count("unregister"),
  posix: { join: count("posix.join") }, types: { isDate: count("types.isDate") },
};

{ const posix = path.posix; console.log("alias", posix.join("a", "b")); }
{ const posix = own; console.log("block", posix.join("a", "b")); }
for (const posix of [own]) console.log("for-of", posix.join("a", "b"));
((posix: any) => console.log("parameter", posix.join("a", "b")))(own);
try { throw own; } catch (posix: any) { console.log("catch", posix.join("a", "b")); }

for (const path of [own]) console.log("for-of", path.posix.join("a", "b"), path.join("a"));
for (const { util } of [{ util: own }]) console.log("for-of object", util.types.isDate(new Date(0), 1));
((path: any) => console.log("parameter", path.posix.join("a", "b")))(own);
{ const { path } = { path: own }; console.log("pattern", path.posix.join("a", "b")); }
switch (1 as number) { case 1: const path = own; console.log("switch", path.posix.join("a", "b")); }
console.log("module", path.posix.join("a", "b"), util.types.isDate(new Date(0)));

{ const ref = new WeakRef(own); console.log("weak", ref.deref() === own); }
for (const ref of [own]) console.log("for-of", ref.deref(1, 2));
{ const ref = new FinalizationRegistry(() => {}); ref.register(own, 1); }
for (const ref of [own]) console.log("for-of", ref.register(1, 2, 3, 4), ref.unregister(1, 2));

const late = () => win.join("a", "b");
const win = path.win32;
console.log("declared later", late());
