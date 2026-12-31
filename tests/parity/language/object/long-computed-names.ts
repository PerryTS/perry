// Long property names read back unchanged, in every form that adds one.
const size = 20_000;
const text = (i: number): string => "k" + i + "_" + "a".repeat(size);

const forms: Record<string, (key: string, i: number) => any> = {
  groupBy: (key, i) => Object.groupBy([i], () => key),
  "??=": (key, i) => { const t: any = {}; t[key] ??= i; return t; },
  "Reflect.set": (key, i) => { const t: any = {}; Reflect.set(t, key, i); return t; },
  defineProperty: (key, i) => Object.defineProperty({}, key, { value: i, enumerable: true }),
  "spread and computed": (key, i) => ({ ...{ id: 1 }, [key]: i }),
  computed: (key, i) => ({ [key]: i }),
  store: (key, i) => { const t: any = {}; t[key] = i; return t; },
  parse: (key, i) => JSON.parse('{"' + key + '":' + i + "}"),
};

function later(rounds: number): number {
  let total = 0;
  for (let i = 0; i < rounds; i++) {
    const s = "later-" + i + "-" + "z".repeat(size + (i % 5) * 4000);
    total += s.length;
  }
  return total;
}

for (const [name, make] of Object.entries(forms)) {
  const kept: any[] = [];
  for (let i = 0; i < 40; i++) kept.push(make(text(i), i));
  later(2000);
  let wrong = 0;
  kept.forEach((object, i) => {
    if (Object.keys(object).pop() !== text(i)) wrong++;
  });
  console.log(name, kept.length, "wrong:", wrong);
}
