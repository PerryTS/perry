// One key-add site, primed on ordinary objects, then handed an object of the
// same key list that is somebody's PROTOTYPE, adding a key that shadows one an
// inherited read already found further up the chain: the read must see the
// new value, so the add must move the prototype-validity word. One loop feeds
// every receiver, so an inlining compiler cannot split the site.
const root: any = { k: 1 };
function mk(i: number): any { const o: any = Object.create(root); o.a = i; return o; }
const P = mk(7);
const Q: any = Object.create(P);
let before = 0;
for (let i = 0; i < 3000; i++) before += Q.k + Q.a;
const objs: any[] = [];
for (let i = 0; i < 3000; i++) objs.push(mk(i));
objs.push(P);
let s = 0;
for (let i = 0; i < objs.length; i++) { objs[i].k = i; s += objs[i].k; }
let after = 0;
for (let i = 0; i < 3000; i++) after += Q.k;
delete root.k;
console.log(s, before, after, Object.keys(P).join(","), Q.k, Object.keys(Q).length);
