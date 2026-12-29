import qs from "node:querystring";

// The codec is user code: it may collect between any two parts of the result.
let garbage: { i: number; s: string }[] = [];
const codec = (text: string) => {
  for (let i = 0; i < 300; i++) garbage.push({ i, s: text + i });
  if (garbage.length > 3000) garbage = [];
  return text;
};
let wrong = 0;
for (let round = 0; round < 300; round++) {
  const names = Array.from({ length: 20 }, (_, i) => `k${round}x${i}`);
  const text = names.map((name, i) => `${name}=v${i}&${name}=w${i}`).join("&");
  const parsed = qs.parse(text, "&", "=", { decodeURIComponent: codec });
  names.forEach((name, i) => {
    if (JSON.stringify(parsed[name]) !== `["v${i}","w${i}"]`) wrong++;
  });
  if (qs.stringify(parsed, "&", "=", { encodeURIComponent: codec }) !== text) wrong++;
}
console.log("wrong", wrong);
