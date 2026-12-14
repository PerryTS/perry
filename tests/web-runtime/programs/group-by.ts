const grouped = Map.groupBy([1, 2, 3], (n: number) => (n % 2 ? "odd" : "even"));
console.log(grouped.get("odd"), grouped.has("even"), grouped.values().next().value);
