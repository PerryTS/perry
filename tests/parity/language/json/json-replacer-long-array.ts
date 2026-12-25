// A replacer function is called for the elements of an array of any length.
const visited = (length: number, stop: number) => {
  const seen: string[] = [];
  const a: any[] = [];
  a.length = length;
  a[1] = "one";
  try {
    return JSON.stringify({ a }, (key, value) => {
      seen.push(key + ":" + typeof value);
      if (key === String(stop)) throw new Error("stopped at " + key);
      return value;
    });
  } catch (e: any) {
    return e.message + " after " + seen.join();
  }
};
for (const length of [3, 9_999_999, 10_000_000, 10_000_001, 12_345_678]) console.log(length, visited(length, 2));
console.log(JSON.stringify([1, [2, { b: 3 }]], (_, value) => (typeof value === "number" ? value + 1 : value)));
