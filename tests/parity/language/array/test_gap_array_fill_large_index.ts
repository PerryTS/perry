// Holes past 16,000,000 dense elements, filled with objects and then with
// numbers: every object is still there after collections.
const first = 16_050_000;
let a: any[] = [];
a = [];
for (let i = 0; i < first; i++) a[i] = i;
a.length = first + 2000;
for (let i = first + 1999; i >= first; i--) a[i] = { index: i, text: "t" + i };
let made = 0;
for (let i = 0; i < 400_000; i++) made += ({ i, s: "x" + i } as any).s.length;
let same = 0;
for (let i = first; i < first + 2000; i++) if (a[i].index === i && a[i].text === "t" + i) same++;
console.log(a.length, a[999], a[first - 1], same, made, first in a);
a.length = first + 2010;
a[first + 2005] = 5; a[first + 2006] = undefined; a[first] = 7;
console.log(a[first], a[first + 2005], first + 2006 in a, first + 2007 in a, a[first + 2].index);
