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

// A subclass that declares a private name its parent also declares has its own element:
// the parent's methods read the parent's field and call the parent's private method, and
// `#x in` answers for the class that names it. Expected output is Node's.
#[test]
fn a_subclass_private_name_is_its_own_element() {
    assert_eq!(
        run_web_source(
            r#"
class A { #x = 1; ax() { return this.#x; } setA(v: number) { this.#x = v; } static has(o: any) { return #x in o; } }
class B extends A { #x = "b"; bx() { return this.#x; } static has(o: any) { return #x in o; } }
const b = new B();
b.setA(5);
console.log(b.ax(), b.bx(), A.has(b), B.has(b), B.has(new A()), Object.keys(b).length);
class P { #m() { return "P"; } callP() { return this.#m(); } name() { return this.#m.name; } }
class Q extends P { #m() { return "Q"; } callQ() { return this.#m(); } }
const q = new Q();
console.log(q.callP(), q.callQ(), q.name());
"#
        ),
        "5 b true true false 0\nP Q #m"
    );
}
