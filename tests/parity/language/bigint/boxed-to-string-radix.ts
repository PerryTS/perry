const big: any = Object(255n);
console.log(big.toString(16), big.toString(2), big.toString(), big.toString(undefined), `${big}`);
console.log(Object(-255n).toString(36), big["toString"](8), BigInt.prototype.toString.call(big, 16));
for (const radix of [1, 37, "x"]) {
  try { console.log(big.toString(radix)); } catch (e: any) { console.log(e.name); }
}
const radix: any = { valueOf: () => 16 };
console.log(big.toString(radix), big.toLocaleString("en-US"), Object(255).toString(16));
