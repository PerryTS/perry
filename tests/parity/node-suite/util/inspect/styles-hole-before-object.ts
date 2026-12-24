// A style that allocates while it colours a hole leaves the element after it intact.
import { inspect } from "node:util";

let kept: any[] = [];
(inspect as any).styles.undefined = (text: string) => {
  kept = [];
  for (let i = 0; i < 30000; i++) kept.push({ i, text: "k" + i });
  return `~${text}~`;
};
for (let round = 0; round < 60; round++) {
  const holes: any[] = [, { round, name: "n" + round }, , [{ deep: "d" + round }]];
  console.log(inspect(holes, { colors: true, depth: 5 }));
}
