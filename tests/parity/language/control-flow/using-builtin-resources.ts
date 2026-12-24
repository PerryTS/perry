// `using` disposes any object that carries [Symbol.dispose], also arrays,
// typed arrays, maps, functions and regular expressions.
const log: string[] = []
function own<T extends object>(value: T, name: string): T & Disposable {
  Object.defineProperty(value, Symbol.dispose, {
    value(this: unknown) { log.push(`${name} ${this === value}`) },
  })
  return value as T & Disposable
}
function flush(label: string): void {
  console.log(label, log.join(" | "))
  log.length = 0
}

const makers: [string, () => object][] = [
  ["array", () => [1, 2, 3]],
  ["empty array", () => []],
  ["frozen later", () => ["a"]],
  ["Uint8Array", () => new Uint8Array(4)],
  ["Uint32Array", () => new Uint32Array(4)],
  ["Float64Array", () => new Float64Array(4)],
  ["BigUint64Array", () => new BigUint64Array(4)],
  ["ArrayBuffer", () => new ArrayBuffer(8)],
  ["DataView", () => new DataView(new ArrayBuffer(8))],
  ["Buffer", () => Buffer.from("abc")],
  ["Map", () => new Map([[1, 2]])],
  ["Set", () => new Set([1])],
  ["WeakMap", () => new WeakMap()],
  ["WeakSet", () => new WeakSet()],
  ["Date", () => new Date(0)],
  ["RegExp", () => /x/],
  ["Error", () => new Error("e")],
  ["Promise", () => Promise.resolve(1)],
  ["function", () => function f() {}],
  ["arrow", () => () => 1],
  ["object", () => ({ a: 1 })],
]
for (const [name, make] of makers) {
  try {
    {
      using x = own(make(), name)
      log.push(`body ${typeof x}`)
    }
  } catch (e) {
    log.push(`threw ${e}`)
  }
  flush(name)
}

// frozen after the disposer was added
{
  using x = Object.freeze(own([1, 2], "frozen"))
  log.push(`body ${x.length}`)
}
flush("frozen")

// a disposer inherited from the prototype
class List extends Array<number> {
  [Symbol.dispose](): void { log.push(`list ${this.length}`) }
}
{
  using x = new List()
  x.push(1, 2)
  log.push("body")
}
flush("subclass")

// the disposer changes the array and allocates
{
  const a: number[] = [1]
  Object.defineProperty(a, Symbol.dispose, {
    value(this: number[]) {
      for (let i = 0; i < 5000; i++) this.push(i)
      log.push(`grown ${this.length} ${a.length} ${this === a}`)
    },
  })
  using x = a as number[] & Disposable
  log.push(`body ${x.length}`)
}
flush("growing")

// resources without a disposer are rejected before the body runs
for (const [name, make] of makers) {
  try {
    using x = make() as Disposable
    log.push("body ran")
  } catch (e) {
    log.push((e as Error).name)
  }
}
flush("rejected")

// a disposer that is not callable
try {
  const a = Object.assign([1], { [Symbol.dispose]: 5 })
  using x = a as unknown as Disposable
  log.push("body ran")
} catch (e) {
  log.push((e as Error).name)
}
flush("not callable")

// await using: the asynchronous disposer first, else the synchronous one
async function asynchronous(): Promise<void> {
  {
    const a = [1, 2]
    Object.defineProperty(a, Symbol.asyncDispose, {
      async value(this: number[]) { await null; log.push(`async ${this.length}`) },
    })
    await using x = a as unknown as AsyncDisposable
    log.push("body")
  }
  flush("await using")
  {
    await using x = own(new Uint8Array(3), "sync")
    log.push(`body ${x.length}`)
  }
  flush("await using, sync disposer")
}
await asynchronous()
export {}
