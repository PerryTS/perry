// A class made by a function prints as a class each time the function runs.
const mk = (i: any) => { class K { static s = i; static m() {} } return K; };
console.log(mk(1), [mk(2)], mk(3)); 
const mk2 = (B: any) => class extends B { static t = 1; }; console.log(mk2(Map), [mk2(Map)], { a: mk2(Array) }, mk2(mk(4)));
const mk3 = () => { class E {} return E; }; mk3(); const E: any = mk3(); console.log(E, [E], String(E), typeof E, new E(), [new E()], E.name);
E.extra = 1; console.log(E, [E]); console.log([[[[E]]]], new Map([[E, E]]), new Set([mk3()]));
const mk4 = () => class { static [Symbol.toStringTag] = "T"; }; mk4(); console.log([mk4()]);
const mk5 = () => class N extends null {}; mk5(); console.log([mk5()]);
console.log("%s %o %O %j", mk3(), mk3(), mk3(), mk3()); console.log(`${[mk3()].map(String)}`);
const mk6 = () => class Q { static name = "other"; }; mk6(); console.log([mk6()]);
