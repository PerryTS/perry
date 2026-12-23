// A class another module declares keeps the slot of its computed-key and
// private fields too: every named field after one, a subclass's in any
// module included, reads and writes its own value.
import { ImportedBase, ImportedWrites, ImportedMembers, ImportedSame } from "./fixtures/computed_key_base.ts";
import { Again, ImportedPrivate, ImportedTotal } from "./fixtures/computed_key_reexport.ts";
import { Middle } from "./fixtures/computed_key_middle.ts";
import cjs from "./fixtures/computed_key_cjs.cjs";
import * as ns from "./fixtures/computed_key_reexport.ts";

class Direct extends ImportedBase { d = 4; tot() { return this.a + this.b + this.d; } }
class ReExported extends Again { d = 4; e = 5; tot() { return this.a + this.b + this.d * 10 + this.e * 100; } }
class Third extends Middle { t = 20; all() { return this.a + this.b + this.m + this.t; } }
class Named extends ns.ImportedTotal { d = 4; tot() { return this.total + this.d; } }
class Writes extends ImportedWrites { d = 4; own: string[] = []; go(n: number) { this.a = n; this.d += n; this.own.push("o" + n); return [this.push(n), this.a, this.b, this.d, this.own.join("+"), this.list.length].join(); } }
class Private extends ImportedPrivate { d = 4; tot() { return this.hidden() + this.b * 10 + this.c * 100 + this.d * 1000; } front(n: number) { this.a = n; this.d += n; return [this.a, this.b, this.d, this.hidden()].join(); } }
class Members extends ImportedMembers { d = 4; tot() { return this.a + this.b * 10 + this.d * 100; } }
class Same extends ImportedSame { d = 4; tot() { return this.a + this.b * 10 + this.z * 100 + this.c * 1000 + this.d * 10000; } }
class FromCjs extends cjs.CjsBase { d = 4; tot() { return (this as any).sum() + this.d * 100; } }
class Deep extends Direct { [Symbol.for("deep")] = "D"; f = 6; far() { return this.tot() + this.f * 10; } }

for (let i = 0; i < 3; i++) {
  const all: any[] = [new Direct(), new ReExported(), new Third(), new Named(), new Writes(), new Private(), new Members(), new Same(), new FromCjs(), new Deep(), new ImportedTotal(), new ImportedPrivate(), new ImportedSame()];
  const [direct, re, third, named, writes, priv, members, same, fromCjs, deep, total, plain, plainSame] = all;
  console.log(direct.tot(), direct.d, direct.b, re.tot(), re.e, third.all(), third.mid(), third.t, third.base());
  console.log(named.add(i), named.tot(), writes.go(i), writes.go(5), priv.tot(), priv.d, priv.front(i), members.tot(), same.tot(), same.z);
  console.log(fromCjs.tot(), fromCjs.d, fromCjs.b, fromCjs.late, deep.far(), deep.f, total.add(2), plain.b, plain.c, plain.hidden(), plainSame.a, plainSame.c);
  direct.d = 7; direct.a = 9; direct.b = 8; third.t = "t"; re.e = [i]; re.e.push(3); writes.d = { i }; plain.c = "c"; fromCjs.d--; deep.f++;
  for (const o of all) console.log(JSON.stringify(o), Object.keys(o).join());
}
