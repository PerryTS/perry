// The text of the TypeError names the trap that the operation asks for.
const attempt = (label, run) => {
  try {
    console.log(label, run())
  } catch (error) {
    console.log(label, error.name, error.message)
  }
}
const revoked = (target) => {
  const { proxy, revoke } = Proxy.revocable(target, {})
  revoke()
  return proxy
}
const object = revoked({})
const callable = revoked(function () {})
attempt('get', () => object.a)
attempt('get index', () => object[0])
attempt('get symbol', () => object[Symbol.iterator])
attempt('set', () => { object.a = 1 })
attempt('has', () => 'a' in object)
attempt('delete', () => delete object.a)
attempt('define', () => Object.defineProperty(object, 'a', { value: 1 }))
attempt('descriptor', () => Object.getOwnPropertyDescriptor(object, 'a'))
attempt('hasOwn', () => Object.hasOwn(object, 'a'))
attempt('getPrototypeOf', () => Object.getPrototypeOf(object))
attempt('setPrototypeOf', () => Object.setPrototypeOf(object, null))
attempt('isExtensible', () => Object.isExtensible(object))
attempt('preventExtensions', () => Object.preventExtensions(object))
attempt('freeze', () => Object.freeze(object))
attempt('isFrozen', () => Object.isFrozen(object))
attempt('keys', () => Object.keys(object))
attempt('names', () => Object.getOwnPropertyNames(object))
attempt('entries', () => Object.entries(object))
attempt('assign', () => Object.assign({}, object))
attempt('spread', () => ({ ...object }))
attempt('for in', () => { for (const key in object) console.log(key) })
attempt('apply', () => callable())
attempt('construct', () => new callable())
attempt('method', () => object.method())
attempt('isArray', () => Array.isArray(object))
attempt('instanceof left', () => object instanceof Map)
attempt('instanceof right', () => ({}) instanceof callable)
attempt('string', () => `${object}`)
attempt('number', () => +object)
attempt('stringify', () => JSON.stringify(object))
attempt('stringify inner', () => JSON.stringify({ a: object }))
attempt('stringify function', () => JSON.stringify(callable))
attempt('parse', () => JSON.parse('{"a":1}', function (key, value) { return key === 'a' ? value : object }))
attempt('parse walk', () => JSON.parse('[1,2]', function (key, value) { if (key === '0') this[1] = object; return value }))
attempt('concat', () => [].concat(object))
attempt('from', () => Array.from(object))
attempt('typeof', () => [typeof object, typeof callable])
for (const name of ['get', 'set', 'has', 'deleteProperty', 'defineProperty', 'getOwnPropertyDescriptor', 'getPrototypeOf', 'setPrototypeOf', 'isExtensible', 'preventExtensions', 'ownKeys']) {
  attempt(`Reflect.${name}`, () => Reflect[name](object, name === 'setPrototypeOf' ? null : 'a', {}))
}
attempt('Reflect.apply', () => Reflect.apply(callable, undefined, []))
attempt('Reflect.construct', () => Reflect.construct(callable, []))
