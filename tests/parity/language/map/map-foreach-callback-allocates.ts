// The callback of Map.prototype.forEach and Set.prototype.forEach allocates in a
// loop, where a collection can start, so the callback, its receiver and the
// collection move during the walk. The callback and the receiver are made in the
// call: only the walk keeps them.
type Box = { value: number };
const size = 50;
const rounds = 10;
const makeMap = () => new Map(Array.from({ length: size }, (_, i): [number, Box] => [i, { value: i }]));
const makeSet = () => new Set(Array.from({ length: size }, (_, i): Box => ({ value: i })));

function churn(n: number): string {
  let s = "";
  for (let k = 0; k < n; k++) s = "g" + (k + n) + ":" + s.length;
  return s;
}

function boxOf(value: number): Box {
  const box = { value };
  if (churn(200) !== "g399:6") box.value = -1;
  return box;
}

// Deletes the entry of the walk. Each of the first entries gets a new one behind
// the end, which the walk still visits.
function replace(self: any, key: unknown, value: number): void {
  self.delete(key);
  if (value >= size) return;
  if (self instanceof Map) self.set(value + size, { value: value + size });
  else self.add({ value: value + size });
}

function arrow(walked: any, changes: boolean): boolean {
  const kept: Box[] = [];
  let wrong = 0;
  walked.forEach((v: Box, k: unknown, self: unknown) => {
    if (self !== walked || v.value !== kept.length) wrong++;
    kept.push(boxOf(v.value));
    if (changes) replace(self, k, v.value);
  });
  return wrong === 0 && kept.length === (changes ? 2 * size : size) && kept.every((box, i) => box.value === i);
}

function withReceiver(walked: any, changes: boolean): boolean {
  const visits = changes ? 2 * size : size;
  let wrong = 0;
  let receiver: any;
  walked.forEach(function (this: any, v: Box, k: unknown, self: unknown) {
    if (self !== walked || v.value !== this.count) wrong++;
    this.last = boxOf(v.value);
    this.sum += this.last.value;
    this.count++;
    if (changes) replace(self, k, v.value);
    if (this.count === visits) receiver = this;
  }, { count: 0, sum: 0, last: null, tag: "receiver" });
  return wrong === 0 && receiver.tag === "receiver" && receiver.last.value === visits - 1
    && receiver.sum === (visits * (visits - 1)) / 2;
}

for (const [kind, make] of [["Map", makeMap], ["Set", makeSet]] as [string, () => any][]) {
  for (const changes of [false, true]) {
    let good = 0;
    for (let round = 0; round < rounds; round++) {
      if (arrow(make(), changes)) good++;
      if (withReceiver(make(), changes)) good++;
    }
    console.log(kind, changes, good);
  }
}
