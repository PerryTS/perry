const addon = require('./native/addon.node')

// Top-level classes that read what the addon gives them.
class A { #x = 3; get x() { return this.#x } toString() { return 'A' + this.#x } }
class B extends A { y = 1; same = addon.echo(this) === this }
class Mine extends addon.Counter { static kind = addon.kind(5) }
const b = addon.echo(new B())
console.log(addon.tostr(b), b.x, b.same, addon.isa(b, A), addon.isa(b, Map), new Mine().read(), Mine.kind)
class My extends Error { name = 'My' }
try { addon.thr(new My('m')) } catch (error) { console.log(error instanceof My, error.name, addon.tostr(error)) }

const attempt = (label, run) => {
  try {
    console.log(label, run())
  } catch (error) {
    console.log(label, error?.name, error?.code, error?.message)
  }
}

// A receiver becomes what a sloppy function sees.
const { receiver, resolved, rejected } = addon
console.log('bare', receiver() === globalThis, (0, addon.receiver)() === globalThis)
console.log('method', addon.receiver() === addon)
receiver().process.stdout.write('through the receiver\n')
receiver().console.log('console', typeof receiver().process.stdout)
console.log('null', receiver.call(null) === globalThis, receiver.call(undefined) === globalThis)
console.log('apply', receiver.apply(undefined, []) === globalThis, Reflect.apply(receiver, null, []) === globalThis)
console.log('callback', [0].map(receiver)[0] === globalThis, receiver.bind(null)() === globalThis)
console.log('native call', addon.call(receiver, undefined) === globalThis, addon.call(receiver, null) === globalThis)
for (const primitive of [5, 'text', true, 10n, Symbol.iterator]) {
  const self = receiver.call(primitive)
  console.log(typeof primitive, typeof self, Object.getPrototypeOf(self) === Object(primitive).constructor.prototype, self.valueOf() === primitive)
}

// instanceof
for (const right of [{}, 5, undefined, null, 'x', [], Symbol.iterator]) attempt('isa', () => addon.isa({}, right))
attempt('isa hook object', () => addon.isa({}, { [Symbol.hasInstance]: () => true }))
attempt('isa arrow', () => addon.isa({}, () => {}))
attempt('isa arrow primitive', () => addon.isa(1, () => {}))
attempt('isa proxy', () => addon.isa(new Map(), new Proxy(Map, {})))
class Hooked { static [Symbol.hasInstance]() { throw new RangeError('hook') } }
attempt('isa throws', () => addon.isa({}, Hooked))
attempt('isa class', () => addon.isa(new Hooked(), Hooked))

// ToString
for (const value of [Symbol('s'), Object(Symbol('s')), 1.5, 10n, null, undefined, [1, [2]], { a: 1 }, 'x', true]) attempt('tostr', () => addon.tostr(value))
attempt('tostr primitive', () => addon.tostr({ [Symbol.toPrimitive]: (hint) => hint }))
attempt('tostr symbol result', () => addon.tostr({ toString: () => Symbol('r') }))
attempt('tostr no primitive', () => addon.tostr({ toString: () => ({}), valueOf: () => ({}) }))

// A revoked Proxy
const { proxy, revoke } = Proxy.revocable(function () {}, {})
revoke()
attempt('revoked put', () => addon.put(proxy, 1))
attempt('revoked get', () => addon.get(proxy))
attempt('revoked call', () => addon.call(proxy, undefined))
attempt('revoked tostr', () => addon.tostr(proxy))
attempt('revoked isa', () => addon.isa(proxy, Map))
attempt('revoked isa right', () => addon.isa({}, proxy))

// The receiver of a member of a native class
const { Counter } = addon
const counter = new Counter()
console.log(counter.read(), counter.value, addon.unwrap(counter), Counter.make() === Counter)
const { read, make } = { read: counter.read, make: Counter.make }
const { get: value } = Object.getOwnPropertyDescriptor(Counter.prototype, 'value')
attempt('make', () => make() === globalThis)
for (const self of [undefined, null, 5, {}, Counter.prototype, Object.create(counter), new Proxy(counter, {})]) {
  attempt('read', () => read.call(self))
  attempt('value', () => value.call(self))
  attempt('unwrap', () => addon.unwrap(self))
}
class Derived extends Counter {}
attempt('derived', () => new Derived().read())
attempt('derived value', () => new Derived().value)
attempt('no new', () => Counter() === globalThis)

// A promise of the addon follows a thenable.
const order = []
const settle = (label, promise) => promise.then((v) => order.push([label, 'fulfilled', v]), (e) => order.push([label, 'rejected', String(e)]))
const main = async () => {
  await Promise.all([
    settle('plain', resolved(1)),
    settle('object', resolved({ a: 1 })),
    settle('thenable', resolved({ then(ok) { ok(2) } })),
    settle('nested', resolved({ then(ok) { ok({ then(ok) { ok(3) } }) } })),
    settle('refuses', resolved({ then(ok, no) { no(new Error('no')) } })),
    settle('throws', resolved({ then() { throw new Error('thrown') } })),
    settle('getter', resolved({ get then() { throw new Error('getter') } })),
    settle('promise', resolved(Promise.resolve(4))),
    settle('rejecting', resolved(Promise.reject(new Error('five')))),
    settle('native', resolved(resolved(6))),
    settle('reject', rejected({ then(ok) { ok(7) } }).catch((e) => typeof e.then)),
  ])
  for (const line of order) console.log(...line)
}
main()
