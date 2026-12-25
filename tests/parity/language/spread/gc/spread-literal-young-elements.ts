// Young objects that a spread copies into a long array survive collections, on
// both sides of the spread and when its operand outlives several of them.
let boxes: { v: number }[] = [];
for (let i = 0; i < 5000; i++) boxes.push({ v: i });
for (let round = 0; round < 60; round++) {
  boxes = [...boxes, { v: round }];
  boxes = [{ v: -round }, ...boxes];
}
let sum = 0;
for (const b of boxes) sum += b.v;
console.log(boxes.length, sum, boxes[0].v, boxes[boxes.length - 1].v);

const kept = Array.from({ length: 300 }, (_, i) => ({ v: i, s: `item ${i}` }));
let copies: any[][] = [];
for (let round = 0; round < 400; round++) {
  copies = [...copies.slice(-20), [`${round}`, ...kept, { round }]];
  kept[round % 300] = { v: round, s: `again ${round}` };
}
let text = 0;
for (const copy of copies) for (const e of copy) text += typeof e === "string" ? e.length : (e.s ?? "").length;
console.log(copies.length, copies[20].length, copies[0][301].round, text);
export {};
