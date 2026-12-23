// Classes a module makes while it loads; the program writes their bindings.
import { counter, first, second, table, rows, P1, P2 } from "./_helpers/local_class/later_binding.ts";
const show = (v: any) => JSON.stringify(v);
console.log(first.one.value, second.one.value, first.Counter.peek(), second.Counter.peek());
console.log(first.one.next(), first.one.next(), first.read(), second.read(), new first.Counter().value);
second.write(500); console.log(second.one.value, second.Counter.peek(), new second.Counter().next(), first.one.value);
const third = counter(100); console.log(third.one.next(), third.read(), first.read(), second.read());
rows[0].add(10); rows[2].add(30); console.log(show(rows.map((r) => r.get())));
const more = table([7]); more[0].add(8); console.log(show(more[0].get()), show(rows[1].get()));
console.log(show(P1.make().get()), show(P2.make().get()), show(new P1().get()), P1.make() instanceof P2);
let junk: any[] = []; for (let i = 0; i < 100000; i++) junk = [i, { junk: i }];
console.log(first.one.next(), second.one.next(), rows[0].add(11), show(rows[0].get()));
