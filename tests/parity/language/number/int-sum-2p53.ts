// INTSUM1 R-EXACT-SUM, 2^53: a chain whose magnitude may pass 2^53 stays a
// double (each JS operator rounds there). Fixture of the sabotage
// PERRY_FACTS_SABOTAGE=isum (one more bit): the first compare differs then.
function big(b: number): string[] {
  const x = b << 0;
  const out: string[] = [];
  out.push(String((9007199254740991 + x) === 9007199254740992));
  // A test (the compare consumer): 2^53 - 1 + 2 rounds to 2^53 in JS.
  if ((9007199254740991 + x) === (9007199254740991 + 1)) out.push("eq");
  else out.push("ne");
  out.push(String(9007199254740990 + x), String(9007199254740991 + x - x));
  out.push(String((x << 0) * (x << 0) + 1));
  out.push(String(4503599627370496 + x + x), String(4503599627370495 + (x << 30)));
  out.push(String((4503599627370495 + (x << 30)) > 4503599627370496));
  out.push(String(-4503599627370496 - (x << 30) - (x << 30)));
  return out;
}
console.log(big(1).join(" "));
console.log(big(2).join(" "));
console.log(big(3).join(" "));
console.log(big(-2147483648).join(" "));
