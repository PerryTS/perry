// A class with a [Symbol.dispose]() method that extends a built-in class.
const log: string[] = []
class M extends Map<number, number> { [Symbol.dispose](): void { log.push(`map ${this.size}`) } }
class S extends Set<number> { [Symbol.dispose](): void { log.push(`set ${this.size}`) } }
class U extends Uint8Array { [Symbol.dispose](): void { log.push(`bytes ${this.length}`) } }
class P extends Promise<number> { [Symbol.dispose](): void { log.push(`promise ${this instanceof P}`) } }
class E extends Error { [Symbol.dispose](): void { log.push(`error ${this.message}`) } }
class A extends Array<number> { [Symbol.dispose](): void { log.push(`array ${this.length}`) } }
class R extends RegExp { [Symbol.dispose](): void { log.push(`regexp ${this.source}`) } }
class M2 extends M {}
function run(name: string, make: () => any): void {
  try { using x = make(); log.push("body") } catch (e) { log.push(`${name} threw ${e}`) }
  console.log(name, log.join(" | "))
  log.length = 0
}
run("Map", () => new M([[1, 2]]))
run("Set", () => new S([1, 2]))
run("Uint8Array", () => new U(3))
run("Promise", () => new P(() => {}))
run("Error", () => new E("text"))
run("Array", () => A.of(1, 2))
run("RegExp", () => new R("ab"))
run("two levels", () => new M2())
{ using x = new M([[1, 2]]); log.push("body") }
{ using x = new S([1]); log.push("body") }
{ using x = new U(2); log.push("body") }
{ using x = new E("direct"); log.push("body") }
console.log(log.join(" | "))
log.length = 0
// a Proxy around a disposable object
run("Proxy", () => new Proxy({ [Symbol.dispose]() { log.push("proxied") } }, {}))
run("Proxy of a class", () => new Proxy(new (class { [Symbol.dispose](): void { log.push("proxied class") } })(), {}))
run("Proxy with a get trap", () => new Proxy({}, { get: (_t, k) => (k === Symbol.dispose ? () => log.push("trap") : undefined) }))
try { using x = new Proxy({}, {}) as any; log.push("body ran") } catch (e) { log.push((e as Error).name) }
console.log(log.join(" | "))
export {}
