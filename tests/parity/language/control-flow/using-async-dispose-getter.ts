// `await using` reads [Symbol.asyncDispose] first and falls back to
// [Symbol.dispose]; the first read may be a getter that allocates.
const log: string[] = []
let kept: unknown[] = []
function churn(): undefined {
  for (let i = 0; i < 20000; i++) kept.push({ i, text: "item " + i, list: [i, i + 1] })
  kept = []
  return undefined
}
function resource<T extends object>(value: T, name: string): T {
  Object.defineProperty(value, Symbol.asyncDispose, { get: churn })
  Object.defineProperty(value, Symbol.dispose, {
    value(this: any) { log.push(`${name} ${this === value} ${this.tag}`) },
  })
  ;(value as any).tag = "tag of " + name
  return value
}
class Plain {
  tag = "class tag"
  get [Symbol.asyncDispose](): any { return churn() }
  [Symbol.dispose](): void { log.push(`class ${this.tag}`) }
}
async function main(): Promise<void> {
  for (let round = 0; round < 3; round++) {
    { await using x = resource({ a: 1 }, "object") as any; log.push(`body ${x.a}`) }
    { await using x = resource([1, 2, 3], "array") as any; log.push(`body ${x.length}`) }
    { await using x = resource(new Map([[1, "one"]]), "map") as any; log.push(`body ${x.get(1)}`) }
    { await using x = resource(new Uint8Array([7, 8]), "bytes") as any; log.push(`body ${x[1]}`) }
    { await using x = new Plain() as any; log.push(`body ${x.tag}`) }
    console.log(log.join(" | "))
    log.length = 0
  }
  // no disposer at all, after the getter ran
  for (const value of [{}, [1], new Map()]) {
    Object.defineProperty(value, Symbol.asyncDispose, { get: churn })
    try { await using x = value as any; log.push("body ran") } catch (e) { log.push((e as Error).name) }
  }
  console.log(log.join(" | "))
}
await main()
export {}
