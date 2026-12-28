// A getter of a Date, an Error, a Map or a Set allocates while a copy reads the source, and so does
// a setter of the target. A collection there moves the source, the target and the values read before.
const churn = (): number => { const kept: any[] = []; for (let i = 0; i < 600; i++) kept.push({ i, text: "z" + i }); return kept.length; };
const kinds: (() => any)[] = [() => new Error("e"), () => new Date(0), () => new Map(), () => new Set()];
let wrong = 0;
for (let round = 0; round < 300; round++) {
  for (const make of kinds) {
    const source = make();
    source.plain = { round };
    Object.defineProperty(source, "hot", { enumerable: true, get: churn });
    source.text = "t" + round;
    source[Symbol("tag")] = { round };
    const copy: any = { ...source, tail: 7 };
    const [tag] = Object.getOwnPropertySymbols(copy);
    if (copy.plain.round !== round || copy.hot !== 600 || copy.text !== "t" + round || copy.tail !== 7 || copy[tag].round !== round) wrong++;
    const target: any = { set text(value: string) { churn(); this.kept = value; } };
    Object.assign(target, source);
    if (target.kept !== "t" + round || target.plain.round !== round) wrong++;
  }
}
console.log("wrong", wrong);
