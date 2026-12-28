const record: any = { then: 1 };
console.log(record.then, [1, 2].map((value) => value * 2).join(","));
setTimeout(() => console.log("timer"), 1);
