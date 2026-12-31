// A BigInt or a decimal string keeps all its digits in every style, and the
// currency symbol is the one of the region, which may be the code itself.
const big = 12345678901234567890n;
const text = "-98765432109876543210.125";
const options: any[] = [
  {}, { style: "currency", currency: "USD" }, { style: "currency", currency: "EUR" },
  { style: "currency", currency: "JPY" }, { style: "currency", currency: "CHF", currencyDisplay: "code" },
  { style: "percent" },
  { notation: "scientific", maximumFractionDigits: 20 }, { maximumSignificantDigits: 18 },
];
for (const locale of ["en-US", "de", "de-CH", "de-AT", "fr", "es", "it", "ja", "pl", "hi", "sv"]) {
  for (const option of options) {
    const format = new Intl.NumberFormat(locale, option);
    for (const value of [big, -big, text, 1234.5] as any[]) {
      const parts = format.formatToParts(value);
      const joined = parts.map((p) => p.value).join("");
      console.log(locale, JSON.stringify(option), joined, parts.length, joined === format.format(value));
    }
  }
  console.log(locale, big.toLocaleString(locale, { style: "currency", currency: "EUR" }));
}
// The code stands for the symbol in every notation, and a region can have none
// of the narrow symbols either.
for (const locale of ["de-CH", "de", "bg", "fr-CA", "en-US"]) {
  for (const currencyDisplay of ["symbol", "narrowSymbol", "code"] as const) {
    for (const notation of ["standard", "compact", "scientific", "engineering"] as const) {
      const row = ["EUR", "USD", "CAD"].map((currency) =>
        new Intl.NumberFormat(locale, { style: "currency", currency, currencyDisplay, notation }).format(-5));
      console.log(locale, currencyDisplay, notation, row.join(" | "));
    }
  }
}
const english = new Intl.NumberFormat("en-US");
for (const value of ["1e400", "-0", "1e-7", "  12.50 ", "abc", "", "+5", "-.5", "Infinity", "0b11"]) {
  console.log(JSON.stringify(value), english.format(value as any).length, english.format(value as any).slice(0, 30));
}
console.log(new Intl.NumberFormat("en-US", { style: "percent", maximumFractionDigits: 2 }).format(1.005));
console.log(english.format({ valueOf: () => big } as any), english.format(Object(5n)));
for (const [locale, currency] of [["sv", "USD"], ["zh-TW", "TWD"], ["en-CA", "USD"]]) {
  console.log(locale, new Intl.NumberFormat(locale, { style: "currency", currency }).format(NaN));
}
