const order = (a: string, b: string): number => (a < b ? -1 : a > b ? 1 : 0);
console.log(["b", "a", "C"].sort(order).join(","));
console.log(new Intl.NumberFormat("en-US").format(1234.5));
