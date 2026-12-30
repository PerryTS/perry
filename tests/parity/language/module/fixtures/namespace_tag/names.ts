// A module whose exports are named like the namespace's own tag value and
// like the names a namespace consumer looks for.
export const Module = "own Module";
export function then(): string {
  return "own then";
}
export default "own default";
export * as inner from "./inner.ts";
