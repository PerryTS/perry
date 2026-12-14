export function cached<T>(getter: () => T): () => T {
  return () => getter();
}
export const flag = cached(() => true);
export const pick = <T>(a: T, b: T): T => a;
export const same = (x: number) => x;
export const label = cached(() => "t");
