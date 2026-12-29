// A URI function that throws URIError keeps no copy of its input.
const long = "a".repeat(1 << 20);
const cases: [string, (text: string) => string, string][] = [
  ["decodeURI", decodeURI, long + "%zz"],
  ["decodeURIComponent", decodeURIComponent, long + "%zz"],
  ["encodeURI", encodeURI, long + "\ud800"],
  ["encodeURIComponent", encodeURIComponent, long + "\ud800"],
];
for (const [name, convert, input] of cases) {
  let thrown = 0;
  const before = process.memoryUsage().rss;
  for (let i = 0; i < 300; i++) {
    try {
      convert(input);
    } catch (error) {
      if (error instanceof URIError) thrown++;
    }
  }
  const grown = process.memoryUsage().rss - before;
  console.log(name, thrown, grown < 150 * 1024 * 1024 ? "released" : `grew ${grown}`);
}
