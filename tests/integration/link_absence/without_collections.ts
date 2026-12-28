const values: any[] = [[1, 2], [3, [4]]];
values.forEach((value) => console.log(value.length));
console.log(values.flat(2).join(","), values.concat([5]).length);
console.log(Object.fromEntries([["a", 1]]).a);
