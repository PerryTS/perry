import { Counter } from "./counter.ts"

export function invoke(counter: Counter): number {
  return counter.value()
}
