// The callback of `forEach` allocates enough to collect: each call gets the
// params object, `this` and the captured variables of the ones before it.
const work = () => {
  const made: any[] = [];
  for (let i = 0; i < 4000; i++) made.push({ i, text: "x" + i });
  return made.length;
};

let wrong = 0;
for (let round = 0; round < 60; round++) {
  const params = new URLSearchParams();
  for (let i = 0; i < 30; i++) params.append("key" + i, "value ".repeat(8) + i);
  const receiver = { round };
  let sum = 0;
  let keys = "";
  params.forEach(function (this: any, value, key, owner) {
    work();
    sum += value.length;
    keys += key + ",";
    if (owner !== params || this !== receiver) wrong++;
  }, receiver);
  if (sum !== 1490) wrong++;
  if (keys !== [...params.keys()].join(",") + ",") wrong++;
}
console.log("wrong:", wrong);
