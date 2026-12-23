globalThis.loaded = (globalThis.loaded ?? []).concat("lib");
export const a = 1;
export let count = 0;
export function bump() {
  count++;
}
export default function main() {
  return "main";
}
