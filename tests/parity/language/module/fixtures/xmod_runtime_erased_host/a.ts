export type ColorType = { kind: "grayscale" } | { kind: "rgb" } | { kind: "rgba" };
export function chans(ct: ColorType): number {
  switch (ct.kind) { case "grayscale": return 1; case "rgb": return 3; case "rgba": return 4; }
}
