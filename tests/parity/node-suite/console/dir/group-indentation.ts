// `console.dir` indents every line inside `console.group`, also when it is
// called through a value.
const anyConsole: any = console;
const dir: any = console.dir;
const wide = { first: "x".repeat(40), second: { third: "y".repeat(40) } };

console.group("one");
console.dir(1);
console.dir(wide);
anyConsole.dir(1);
anyConsole.dir(wide, { depth: 0 });
dir([2]);
console.group("two");
console.dir(wide, { depth: 0 });
anyConsole.dir(wide);
[wide].forEach(anyConsole.dir);
console.groupEnd();
console.dir([1]);
console.groupEnd();
console.dir(wide);
anyConsole.dir(1);
