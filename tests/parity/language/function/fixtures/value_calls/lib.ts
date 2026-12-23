export function imported(x: number): string {
  return "imp" + x;
}
export const importedArrow = (x: number) => "arrow" + x;
export function importedRest(...xs: number[]): string {
  return "rest" + xs.length;
}
