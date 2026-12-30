import { EventEmitter } from "node:events";

// No class here writes a constructor: every field is defined after the
// built-in's own initializer, the first class's fields included.
class One extends EventEmitter { n = (this as any)._eventsCount }
class Two extends One { m = this.n + 1 }
class Three extends Two { o = this.m + 1 }
class List extends Array { n = this.length }
class SubList extends List { m = this.n + 1 }
class Table extends Map { n = this.size }
class SubTable extends Table { m = this.n + 1 }
class Signal extends Event { n = this.type }
class SubSignal extends Signal { m = this.n + "!" }

const seen: string[] = [];
const init = (EventEmitter as any).init;
(EventEmitter as any).init = function (options: any) {
  seen.push(`[${Object.keys(this).join()}]`);
  init.call(this, options);
};
const watched = [new One(), new Two(), new Three()] as any[];
(EventEmitter as any).init = init;
console.log("init sees", seen.join(" "));
for (const e of watched) console.log(Object.keys(e).join(), e.n, e.m, e.o);
for (const e of [new One(), new Two(), new Three()] as any[]) console.log(Object.keys(e).join(), e.n, e.m, e.o);
const list = new SubList(3);
console.log(list.length, list.n, list.m);
const table = new SubTable([[1, 2], [3, 4]]);
console.log(table.size, table.n, table.m);
const signal = new SubSignal("tick");
console.log(signal.type, signal.n, signal.m);
