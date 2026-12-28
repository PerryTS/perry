// A pushed spread whose list must grow can collect before it copies: the young
// objects of the source and the list are read again after that. The lists grow
// from the nursery into the old generation.
const run = (): void => {
  let total = 0;
  for (let round = 0; round < 20; round++) {
    const list: any[] = [];
    for (let i = 0; i < 400; i++) list.push(...[{ v: i }, { v: 1 }, `item ${i}`]);
    for (let i = 0; i < list.length; i += 3) total += list[i].v + list[i + 1].v + list[i + 2].length;
  }
  console.log(total);
};
run();
export {};
