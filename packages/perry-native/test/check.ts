// A few lines instead of a test framework, so that the same program runs in
// Node, Bun and Perry and prints the same text in each.
declare const console: { log(line: string): void }

let passed = 0
let failed = 0

function show(value: unknown): string {
  if (typeof value === "bigint") return `${value}n`
  if (Object.is(value, -0)) return "-0"
  return String(value)
}

export function check(name: string, ok: boolean): void {
  if (ok) passed++
  else failed++
  console.log(`${ok ? "ok  " : "FAIL"} ${name}`)
}

export function equal(name: string, actual: unknown, expected: unknown): void {
  const ok = Object.is(actual, expected)
  check(name, ok)
  if (!ok) console.log(`     got ${show(actual)}, expected ${show(expected)}`)
}

export function throws(name: string, kind: Function, run: () => void): void {
  let error: unknown = undefined
  try {
    run()
  } catch (e) {
    error = e
  }
  const ok = error instanceof (kind as new () => unknown)
  check(name, ok)
  if (!ok) console.log(`     got ${error === undefined ? "no error" : String(error)}`)
}

export function finish(): void {
  console.log(`${passed} passed, ${failed} failed`)
  if (failed > 0) throw new Error("the suite failed")
}
