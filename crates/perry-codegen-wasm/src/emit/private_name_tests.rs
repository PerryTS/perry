//! Private names (`#x`) on the web target.

use super::run_web_source;

// Private fields, methods, accessors and statics read and write through their guards in a
// synchronous and an async body, including a destructuring target, `#x in` checks the
// brand, a receiver without the element throws Node's TypeError, and the program's
// enumeration does not list a private field. Expected output is Node's.
#[test]
fn private_members_read_write_and_check_their_brand() {
    assert_eq!(
        run_web_source(
            r#"
class Counter {
  #n = 1;
  #step: number;
  static #made = 0;
  constructor(step: number) { this.#step = step; Counter.#made++; }
  #bump() { this.#n += this.#step; return this.#n; }
  get #twice() { return this.#n * 2; }
  set #value(v: number) { this.#n = v; }
  static get #count() { return Counter.#made; }
  next() { return this.#bump(); }
  reset(v: number) { this.#value = v; this.#n++; return this.#twice; }
  take() { [this.#n, this.#value] = [8, 9]; return this.#n; }
  async log() { await null; this.#n *= 10; console.log("async", this.#n, this.#twice, #n in this); }
  static made() { return Counter.#count; }
  static has(o: any) { return #n in o; }
  static read(o: any) { return o.#n; }
  static call(o: any) { return o.#bump(); }
}
class Sub extends Counter { more() { return this.next() + 100; } }
const c = new Counter(2);
console.log(c.next(), c.next(), c.reset(5), new Sub(3).more(), Counter.made(), c.take());
console.log(Counter.has(c), Counter.has({}), Counter.has(new Sub(1)), Object.keys(c).length, JSON.stringify(c));
for (const f of [() => Counter.read({}), () => Counter.call({}), () => Counter.has(1)]) {
  try { f(); } catch (e: any) { console.log(e.constructor.name, e.message); }
}
c.log();
"#
        ),
        "3 5 12 104 2 9\ntrue false true 0 {}\n\
TypeError Cannot read private member #n from an object whose class did not declare it\n\
TypeError Receiver must be an instance of class Counter\n\
TypeError Cannot use 'in' operator to search for '#n' in 1\nasync 90 180 true"
    );
}

// `++`, `--` and `+=` on a private accessor read it once through its getter and write
// the stepped value through its setter, for an instance and a static accessor; a
// getter-only accessor throws Node's TypeError. Expected output is Node's.
#[test]
fn private_accessor_updates_run_the_getter_and_setter() {
    assert_eq!(
        run_web_source(
            r#"
class C {
  #v = 1;
  static #s = 10;
  get #g() { return this.#v; }
  set #g(v: number) { this.#v = v; }
  static get #sg() { return C.#s; }
  static set #sg(v: number) { C.#s = v; }
  get #ro() { return 0; }
  post() { const r = this.#g++; return [r, this.#v].join(","); }
  pre() { const r = ++this.#g; return [r, this.#v].join(","); }
  down() { const a = this.#g--; const b = --this.#g; return [a, b, this.#v].join(","); }
  add() { const r = (this.#g += 5); return [r, this.#v].join(","); }
  stat() { const a = C.#sg++; const b = --C.#sg; return [a, b, C.#s].join(","); }
  ro() { try { this.#ro++; } catch (e: any) { return e.constructor.name + " " + e.message; } }
}
const c = new C();
console.log(c.post(), c.pre(), c.down(), c.add(), c.stat(), c.ro());
"#
        ),
        "1,2 3,3 3,1,1 6,6 10,10,10 TypeError '#ro' was defined without a setter"
    );
}
