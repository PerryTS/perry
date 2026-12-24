// A call is inlined with statements in front of it: its argument, the callee's
// constants, extra arguments. They run once, in order, and only when the call
// does, wherever the call stands. Each position is tried with each callee.
const log: string[] = [];
const say = (t: string): string => { log.push(t); return t; };
function inc(x: any): any { return x + 1; }
function dec(o: { i: number }): number { return --o.i; }
function pre(n: number): number { return ++n; }
function cst(o: any): any { const t = o.i - 1; return (o.i = t); }
const show = (n: string, f: () => any) => { log.length = 0; let r: any; try { r = JSON.stringify(f()); } catch (e: any) { r = e?.name + ": " + e?.message; } console.log(n, r, log.join(",")); };
function t0(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any, b: any = inc(x)) => [a, b]; return [f(1), f(1, 2), f(3)]; }
show("default param, any", t0);
function t1(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any, b: any = dec(o)) => [a, b]; return [f(1), f(1, 2), f(3)]; }
show("default param, object", t1);
function t2(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any, b: any = pre(m)) => [a, b]; return [f(1), f(1, 2), f(3)]; }
show("default param, written", t2);
function t3(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any, b: any = cst(o)) => [a, b]; return [f(1), f(1, 2), f(3)]; }
show("default param, const", t3);
function t4(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any, b: any = (inc as any)(x, say("e"))) => [a, b]; return [f(1), f(1, 2), f(3)]; }
show("default param, extra", t4);
function t5(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any, b: any = inc(x) + dec(o)) => [a, b]; return [f(1), f(1, 2), f(3)]; }
show("default param, two", t5);
function t6(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any, b: any = inc(inc(x))) => [a, b]; return [f(1), f(1, 2), f(3)]; }
show("default param, nested", t6);
function t7(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any = inc(x), b: any = (say("d"), inc(x))) => [a, b]; return [f(), f(undefined, 2)]; }
show("default of default, any", t7);
function t8(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any = dec(o), b: any = (say("d"), dec(o))) => [a, b]; return [f(), f(undefined, 2)]; }
show("default of default, object", t8);
function t9(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any = pre(m), b: any = (say("d"), pre(m))) => [a, b]; return [f(), f(undefined, 2)]; }
show("default of default, written", t9);
function t10(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any = cst(o), b: any = (say("d"), cst(o))) => [a, b]; return [f(), f(undefined, 2)]; }
show("default of default, const", t10);
function t11(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any = (inc as any)(x, say("e")), b: any = (say("d"), (inc as any)(x, say("e")))) => [a, b]; return [f(), f(undefined, 2)]; }
show("default of default, extra", t11);
function t12(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any = inc(x) + dec(o), b: any = (say("d"), inc(x) + dec(o))) => [a, b]; return [f(), f(undefined, 2)]; }
show("default of default, two", t12);
function t13(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (a: any = inc(inc(x)), b: any = (say("d"), inc(inc(x)))) => [a, b]; return [f(), f(undefined, 2)]; }
show("default of default, nested", t13);
function t14(): any { let x: any = 1, m = 1; const o = { i: 4 }; const { p = inc(x), q = (say("q"), inc(x)) } = { p: 1 } as any; return [p, q]; }
show("pattern default, any", t14);
function t15(): any { let x: any = 1, m = 1; const o = { i: 4 }; const { p = dec(o), q = (say("q"), dec(o)) } = { p: 1 } as any; return [p, q]; }
show("pattern default, object", t15);
function t16(): any { let x: any = 1, m = 1; const o = { i: 4 }; const { p = pre(m), q = (say("q"), pre(m)) } = { p: 1 } as any; return [p, q]; }
show("pattern default, written", t16);
function t17(): any { let x: any = 1, m = 1; const o = { i: 4 }; const { p = cst(o), q = (say("q"), cst(o)) } = { p: 1 } as any; return [p, q]; }
show("pattern default, const", t17);
function t18(): any { let x: any = 1, m = 1; const o = { i: 4 }; const { p = (inc as any)(x, say("e")), q = (say("q"), (inc as any)(x, say("e"))) } = { p: 1 } as any; return [p, q]; }
show("pattern default, extra", t18);
function t19(): any { let x: any = 1, m = 1; const o = { i: 4 }; const { p = inc(x) + dec(o), q = (say("q"), inc(x) + dec(o)) } = { p: 1 } as any; return [p, q]; }
show("pattern default, two", t19);
function t20(): any { let x: any = 1, m = 1; const o = { i: 4 }; const { p = inc(inc(x)), q = (say("q"), inc(inc(x))) } = { p: 1 } as any; return [p, q]; }
show("pattern default, nested", t20);
function t21(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { a: any = inc(x); b: any = (say("b"), inc(x)); } return [new A(), new A()]; }
show("instance field, any", t21);
function t22(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { a: any = dec(o); b: any = (say("b"), dec(o)); } return [new A(), new A()]; }
show("instance field, object", t22);
function t23(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { a: any = pre(m); b: any = (say("b"), pre(m)); } return [new A(), new A()]; }
show("instance field, written", t23);
function t24(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { a: any = cst(o); b: any = (say("b"), cst(o)); } return [new A(), new A()]; }
show("instance field, const", t24);
function t25(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { a: any = (inc as any)(x, say("e")); b: any = (say("b"), (inc as any)(x, say("e"))); } return [new A(), new A()]; }
show("instance field, extra", t25);
function t26(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { a: any = inc(x) + dec(o); b: any = (say("b"), inc(x) + dec(o)); } return [new A(), new A()]; }
show("instance field, two", t26);
function t27(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { a: any = inc(inc(x)); b: any = (say("b"), inc(inc(x))); } return [new A(), new A()]; }
show("instance field, nested", t27);
function t28(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { static a: any = inc(x); static b: any = (say("b"), inc(x)); } return [(A as any).a, (A as any).b]; }
show("static field, any", t28);
function t29(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { static a: any = dec(o); static b: any = (say("b"), dec(o)); } return [(A as any).a, (A as any).b]; }
show("static field, object", t29);
function t30(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { static a: any = pre(m); static b: any = (say("b"), pre(m)); } return [(A as any).a, (A as any).b]; }
show("static field, written", t30);
function t31(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { static a: any = cst(o); static b: any = (say("b"), cst(o)); } return [(A as any).a, (A as any).b]; }
show("static field, const", t31);
function t32(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { static a: any = (inc as any)(x, say("e")); static b: any = (say("b"), (inc as any)(x, say("e"))); } return [(A as any).a, (A as any).b]; }
show("static field, extra", t32);
function t33(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { static a: any = inc(x) + dec(o); static b: any = (say("b"), inc(x) + dec(o)); } return [(A as any).a, (A as any).b]; }
show("static field, two", t33);
function t34(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { static a: any = inc(inc(x)); static b: any = (say("b"), inc(inc(x))); } return [(A as any).a, (A as any).b]; }
show("static field, nested", t34);
function t35(): any { let x: any = 1, m = 1; const o = { i: 4 }; let r: any; class A { static { r = (say("b"), inc(x)); } } return [r, typeof A]; }
show("static block, any", t35);
function t36(): any { let x: any = 1, m = 1; const o = { i: 4 }; let r: any; class A { static { r = (say("b"), dec(o)); } } return [r, typeof A]; }
show("static block, object", t36);
function t37(): any { let x: any = 1, m = 1; const o = { i: 4 }; let r: any; class A { static { r = (say("b"), pre(m)); } } return [r, typeof A]; }
show("static block, written", t37);
function t38(): any { let x: any = 1, m = 1; const o = { i: 4 }; let r: any; class A { static { r = (say("b"), cst(o)); } } return [r, typeof A]; }
show("static block, const", t38);
function t39(): any { let x: any = 1, m = 1; const o = { i: 4 }; let r: any; class A { static { r = (say("b"), (inc as any)(x, say("e"))); } } return [r, typeof A]; }
show("static block, extra", t39);
function t40(): any { let x: any = 1, m = 1; const o = { i: 4 }; let r: any; class A { static { r = (say("b"), inc(x) + dec(o)); } } return [r, typeof A]; }
show("static block, two", t40);
function t41(): any { let x: any = 1, m = 1; const o = { i: 4 }; let r: any; class A { static { r = (say("b"), inc(inc(x))); } } return [r, typeof A]; }
show("static block, nested", t41);
function t42(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { ["k" + (inc(x))]: 1, [(say("k"), "z" + (inc(x)))]: inc(x) }; }
show("computed key, any", t42);
function t43(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { ["k" + (dec(o))]: 1, [(say("k"), "z" + (dec(o)))]: dec(o) }; }
show("computed key, object", t43);
function t44(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { ["k" + (pre(m))]: 1, [(say("k"), "z" + (pre(m)))]: pre(m) }; }
show("computed key, written", t44);
function t45(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { ["k" + (cst(o))]: 1, [(say("k"), "z" + (cst(o)))]: cst(o) }; }
show("computed key, const", t45);
function t46(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { ["k" + ((inc as any)(x, say("e")))]: 1, [(say("k"), "z" + ((inc as any)(x, say("e"))))]: (inc as any)(x, say("e")) }; }
show("computed key, extra", t46);
function t47(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { ["k" + (inc(x) + dec(o))]: 1, [(say("k"), "z" + (inc(x) + dec(o)))]: inc(x) + dec(o) }; }
show("computed key, two", t47);
function t48(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { ["k" + (inc(inc(x)))]: 1, [(say("k"), "z" + (inc(inc(x))))]: inc(inc(x)) }; }
show("computed key, nested", t48);
function t49(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { ["k" + (inc(x))]() { return 1; } } return Object.getOwnPropertyNames(A.prototype); }
show("class key, any", t49);
function t50(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { ["k" + (dec(o))]() { return 1; } } return Object.getOwnPropertyNames(A.prototype); }
show("class key, object", t50);
function t51(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { ["k" + (pre(m))]() { return 1; } } return Object.getOwnPropertyNames(A.prototype); }
show("class key, written", t51);
function t52(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { ["k" + (cst(o))]() { return 1; } } return Object.getOwnPropertyNames(A.prototype); }
show("class key, const", t52);
function t53(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { ["k" + ((inc as any)(x, say("e")))]() { return 1; } } return Object.getOwnPropertyNames(A.prototype); }
show("class key, extra", t53);
function t54(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { ["k" + (inc(x) + dec(o))]() { return 1; } } return Object.getOwnPropertyNames(A.prototype); }
show("class key, two", t54);
function t55(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { ["k" + (inc(inc(x)))]() { return 1; } } return Object.getOwnPropertyNames(A.prototype); }
show("class key, nested", t55);
function t56(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = { 0: "a", 1: "b", 2: "c", 3: "d", 4: "e" }; return [t[inc(x)], (say("k"), t)[(inc(x)) % 4]]; }
show("member key, any", t56);
function t57(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = { 0: "a", 1: "b", 2: "c", 3: "d", 4: "e" }; return [t[dec(o)], (say("k"), t)[(dec(o)) % 4]]; }
show("member key, object", t57);
function t58(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = { 0: "a", 1: "b", 2: "c", 3: "d", 4: "e" }; return [t[pre(m)], (say("k"), t)[(pre(m)) % 4]]; }
show("member key, written", t58);
function t59(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = { 0: "a", 1: "b", 2: "c", 3: "d", 4: "e" }; return [t[cst(o)], (say("k"), t)[(cst(o)) % 4]]; }
show("member key, const", t59);
function t60(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = { 0: "a", 1: "b", 2: "c", 3: "d", 4: "e" }; return [t[(inc as any)(x, say("e"))], (say("k"), t)[((inc as any)(x, say("e"))) % 4]]; }
show("member key, extra", t60);
function t61(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = { 0: "a", 1: "b", 2: "c", 3: "d", 4: "e" }; return [t[inc(x) + dec(o)], (say("k"), t)[(inc(x) + dec(o)) % 4]]; }
show("member key, two", t61);
function t62(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = { 0: "a", 1: "b", 2: "c", 3: "d", 4: "e" }; return [t[inc(inc(x))], (say("k"), t)[(inc(inc(x))) % 4]]; }
show("member key, nested", t62);
function t63(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = {}; t[(say("k"), inc(x))] = (say("v"), inc(x)); return t; }
show("member write, any", t63);
function t64(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = {}; t[(say("k"), dec(o))] = (say("v"), dec(o)); return t; }
show("member write, object", t64);
function t65(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = {}; t[(say("k"), pre(m))] = (say("v"), pre(m)); return t; }
show("member write, written", t65);
function t66(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = {}; t[(say("k"), cst(o))] = (say("v"), cst(o)); return t; }
show("member write, const", t66);
function t67(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = {}; t[(say("k"), (inc as any)(x, say("e")))] = (say("v"), (inc as any)(x, say("e"))); return t; }
show("member write, extra", t67);
function t68(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = {}; t[(say("k"), inc(x) + dec(o))] = (say("v"), inc(x) + dec(o)); return t; }
show("member write, two", t68);
function t69(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t: any = {}; t[(say("k"), inc(inc(x)))] = (say("v"), inc(inc(x))); return t; }
show("member write, nested", t69);
function t70(): any { let x: any = 1, m = 1; const o = { i: 4 }; return (say("r"), x = 5, inc(x)); }
show("return comma, any", t70);
function t71(): any { let x: any = 1, m = 1; const o = { i: 4 }; return (say("r"), x = 5, dec(o)); }
show("return comma, object", t71);
function t72(): any { let x: any = 1, m = 1; const o = { i: 4 }; return (say("r"), x = 5, pre(m)); }
show("return comma, written", t72);
function t73(): any { let x: any = 1, m = 1; const o = { i: 4 }; return (say("r"), x = 5, cst(o)); }
show("return comma, const", t73);
function t74(): any { let x: any = 1, m = 1; const o = { i: 4 }; return (say("r"), x = 5, (inc as any)(x, say("e"))); }
show("return comma, extra", t74);
function t75(): any { let x: any = 1, m = 1; const o = { i: 4 }; return (say("r"), x = 5, inc(x) + dec(o)); }
show("return comma, two", t75);
function t76(): any { let x: any = 1, m = 1; const o = { i: 4 }; return (say("r"), x = 5, inc(inc(x))); }
show("return comma, nested", t76);
function t77(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => (say("r"), x = 5, inc(x)); return f(); }
show("arrow comma, any", t77);
function t78(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => (say("r"), x = 5, dec(o)); return f(); }
show("arrow comma, object", t78);
function t79(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => (say("r"), x = 5, pre(m)); return f(); }
show("arrow comma, written", t79);
function t80(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => (say("r"), x = 5, cst(o)); return f(); }
show("arrow comma, const", t80);
function t81(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => (say("r"), x = 5, (inc as any)(x, say("e"))); return f(); }
show("arrow comma, extra", t81);
function t82(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => (say("r"), x = 5, inc(x) + dec(o)); return f(); }
show("arrow comma, two", t82);
function t83(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => (say("r"), x = 5, inc(inc(x))); return f(); }
show("arrow comma, nested", t83);
function t84(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => inc(x); return [f(), f()]; }
show("arrow, any", t84);
function t85(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => dec(o); return [f(), f()]; }
show("arrow, object", t85);
function t86(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => pre(m); return [f(), f()]; }
show("arrow, written", t86);
function t87(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => cst(o); return [f(), f()]; }
show("arrow, const", t87);
function t88(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => (inc as any)(x, say("e")); return [f(), f()]; }
show("arrow, extra", t88);
function t89(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => inc(x) + dec(o); return [f(), f()]; }
show("arrow, two", t89);
function t90(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = () => inc(inc(x)); return [f(), f()]; }
show("arrow, nested", t90);
function t91(): any { let x: any = 1, m = 1; const o = { i: 4 }; return `${inc(x)}/${(say("t"), x = 4, inc(x))}/${inc(x)}`; }
show("template, any", t91);
function t92(): any { let x: any = 1, m = 1; const o = { i: 4 }; return `${dec(o)}/${(say("t"), x = 4, dec(o))}/${dec(o)}`; }
show("template, object", t92);
function t93(): any { let x: any = 1, m = 1; const o = { i: 4 }; return `${pre(m)}/${(say("t"), x = 4, pre(m))}/${pre(m)}`; }
show("template, written", t93);
function t94(): any { let x: any = 1, m = 1; const o = { i: 4 }; return `${cst(o)}/${(say("t"), x = 4, cst(o))}/${cst(o)}`; }
show("template, const", t94);
function t95(): any { let x: any = 1, m = 1; const o = { i: 4 }; return `${(inc as any)(x, say("e"))}/${(say("t"), x = 4, (inc as any)(x, say("e")))}/${(inc as any)(x, say("e"))}`; }
show("template, extra", t95);
function t96(): any { let x: any = 1, m = 1; const o = { i: 4 }; return `${inc(x) + dec(o)}/${(say("t"), x = 4, inc(x) + dec(o))}/${inc(x) + dec(o)}`; }
show("template, two", t96);
function t97(): any { let x: any = 1, m = 1; const o = { i: 4 }; return `${inc(inc(x))}/${(say("t"), x = 4, inc(inc(x)))}/${inc(inc(x))}`; }
show("template, nested", t97);
function t98(): any { let x: any = 1, m = 1; const o = { i: 4 }; const tag = (s: any, ...v: any[]) => s.join("_") + v.join(); return tag`a${inc(x)}b${(say("t"), inc(x))}c`; }
show("tagged, any", t98);
function t99(): any { let x: any = 1, m = 1; const o = { i: 4 }; const tag = (s: any, ...v: any[]) => s.join("_") + v.join(); return tag`a${dec(o)}b${(say("t"), dec(o))}c`; }
show("tagged, object", t99);
function t100(): any { let x: any = 1, m = 1; const o = { i: 4 }; const tag = (s: any, ...v: any[]) => s.join("_") + v.join(); return tag`a${pre(m)}b${(say("t"), pre(m))}c`; }
show("tagged, written", t100);
function t101(): any { let x: any = 1, m = 1; const o = { i: 4 }; const tag = (s: any, ...v: any[]) => s.join("_") + v.join(); return tag`a${cst(o)}b${(say("t"), cst(o))}c`; }
show("tagged, const", t101);
function t102(): any { let x: any = 1, m = 1; const o = { i: 4 }; const tag = (s: any, ...v: any[]) => s.join("_") + v.join(); return tag`a${(inc as any)(x, say("e"))}b${(say("t"), (inc as any)(x, say("e")))}c`; }
show("tagged, extra", t102);
function t103(): any { let x: any = 1, m = 1; const o = { i: 4 }; const tag = (s: any, ...v: any[]) => s.join("_") + v.join(); return tag`a${inc(x) + dec(o)}b${(say("t"), inc(x) + dec(o))}c`; }
show("tagged, two", t103);
function t104(): any { let x: any = 1, m = 1; const o = { i: 4 }; const tag = (s: any, ...v: any[]) => s.join("_") + v.join(); return tag`a${inc(inc(x))}b${(say("t"), inc(inc(x)))}c`; }
show("tagged, nested", t104);
function t105(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x > 0 ? inc(x) : 0, x < 0 ? inc(x) : 0, x > 0 ? 0 : inc(x), x < 0 ? (say("no"), inc(x)) : (say("yes"), inc(x))]; }
show("cond arms, any", t105);
function t106(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x > 0 ? dec(o) : 0, x < 0 ? dec(o) : 0, x > 0 ? 0 : dec(o), x < 0 ? (say("no"), dec(o)) : (say("yes"), dec(o))]; }
show("cond arms, object", t106);
function t107(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x > 0 ? pre(m) : 0, x < 0 ? pre(m) : 0, x > 0 ? 0 : pre(m), x < 0 ? (say("no"), pre(m)) : (say("yes"), pre(m))]; }
show("cond arms, written", t107);
function t108(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x > 0 ? cst(o) : 0, x < 0 ? cst(o) : 0, x > 0 ? 0 : cst(o), x < 0 ? (say("no"), cst(o)) : (say("yes"), cst(o))]; }
show("cond arms, const", t108);
function t109(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x > 0 ? (inc as any)(x, say("e")) : 0, x < 0 ? (inc as any)(x, say("e")) : 0, x > 0 ? 0 : (inc as any)(x, say("e")), x < 0 ? (say("no"), (inc as any)(x, say("e"))) : (say("yes"), (inc as any)(x, say("e")))]; }
show("cond arms, extra", t109);
function t110(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x > 0 ? inc(x) + dec(o) : 0, x < 0 ? inc(x) + dec(o) : 0, x > 0 ? 0 : inc(x) + dec(o), x < 0 ? (say("no"), inc(x) + dec(o)) : (say("yes"), inc(x) + dec(o))]; }
show("cond arms, two", t110);
function t111(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x > 0 ? inc(inc(x)) : 0, x < 0 ? inc(inc(x)) : 0, x > 0 ? 0 : inc(inc(x)), x < 0 ? (say("no"), inc(inc(x))) : (say("yes"), inc(inc(x)))]; }
show("cond arms, nested", t111);
function t112(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x && inc(x), 0 && inc(x), x || inc(x), 0 || inc(x), null ?? inc(x), x ?? inc(x), (x && inc(x)) || inc(x)]; }
show("and or, any", t112);
function t113(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x && dec(o), 0 && dec(o), x || dec(o), 0 || dec(o), null ?? dec(o), x ?? dec(o), (x && dec(o)) || dec(o)]; }
show("and or, object", t113);
function t114(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x && pre(m), 0 && pre(m), x || pre(m), 0 || pre(m), null ?? pre(m), x ?? pre(m), (x && pre(m)) || pre(m)]; }
show("and or, written", t114);
function t115(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x && cst(o), 0 && cst(o), x || cst(o), 0 || cst(o), null ?? cst(o), x ?? cst(o), (x && cst(o)) || cst(o)]; }
show("and or, const", t115);
function t116(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x && (inc as any)(x, say("e")), 0 && (inc as any)(x, say("e")), x || (inc as any)(x, say("e")), 0 || (inc as any)(x, say("e")), null ?? (inc as any)(x, say("e")), x ?? (inc as any)(x, say("e")), (x && (inc as any)(x, say("e"))) || (inc as any)(x, say("e"))]; }
show("and or, extra", t116);
function t117(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x && inc(x) + dec(o), 0 && inc(x) + dec(o), x || inc(x) + dec(o), 0 || inc(x) + dec(o), null ?? inc(x) + dec(o), x ?? inc(x) + dec(o), (x && inc(x) + dec(o)) || inc(x) + dec(o)]; }
show("and or, two", t117);
function t118(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [x && inc(inc(x)), 0 && inc(inc(x)), x || inc(inc(x)), 0 || inc(inc(x)), null ?? inc(inc(x)), x ?? inc(inc(x)), (x && inc(inc(x))) || inc(inc(x))]; }
show("and or, nested", t118);
function t119(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 0, b: any = 1, c: any = null; a ||= inc(x); a ||= inc(x); b &&= inc(x); c ??= inc(x); c ??= inc(x); return [a, b, c]; }
show("logical assign, any", t119);
function t120(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 0, b: any = 1, c: any = null; a ||= dec(o); a ||= dec(o); b &&= dec(o); c ??= dec(o); c ??= dec(o); return [a, b, c]; }
show("logical assign, object", t120);
function t121(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 0, b: any = 1, c: any = null; a ||= pre(m); a ||= pre(m); b &&= pre(m); c ??= pre(m); c ??= pre(m); return [a, b, c]; }
show("logical assign, written", t121);
function t122(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 0, b: any = 1, c: any = null; a ||= cst(o); a ||= cst(o); b &&= cst(o); c ??= cst(o); c ??= cst(o); return [a, b, c]; }
show("logical assign, const", t122);
function t123(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 0, b: any = 1, c: any = null; a ||= (inc as any)(x, say("e")); a ||= (inc as any)(x, say("e")); b &&= (inc as any)(x, say("e")); c ??= (inc as any)(x, say("e")); c ??= (inc as any)(x, say("e")); return [a, b, c]; }
show("logical assign, extra", t123);
function t124(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 0, b: any = 1, c: any = null; a ||= inc(x) + dec(o); a ||= inc(x) + dec(o); b &&= inc(x) + dec(o); c ??= inc(x) + dec(o); c ??= inc(x) + dec(o); return [a, b, c]; }
show("logical assign, two", t124);
function t125(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 0, b: any = 1, c: any = null; a ||= inc(inc(x)); a ||= inc(inc(x)); b &&= inc(inc(x)); c ??= inc(inc(x)); c ??= inc(inc(x)); return [a, b, c]; }
show("logical assign, nested", t125);
function t126(): any { let x: any = 1, m = 1; const o = { i: 4 }; const n: any = null, f: any = (v: any) => v; return [n?.a(inc(x)), n?.[inc(x)], f?.(inc(x))]; }
show("optional, any", t126);
function t127(): any { let x: any = 1, m = 1; const o = { i: 4 }; const n: any = null, f: any = (v: any) => v; return [n?.a(dec(o)), n?.[dec(o)], f?.(dec(o))]; }
show("optional, object", t127);
function t128(): any { let x: any = 1, m = 1; const o = { i: 4 }; const n: any = null, f: any = (v: any) => v; return [n?.a(pre(m)), n?.[pre(m)], f?.(pre(m))]; }
show("optional, written", t128);
function t129(): any { let x: any = 1, m = 1; const o = { i: 4 }; const n: any = null, f: any = (v: any) => v; return [n?.a(cst(o)), n?.[cst(o)], f?.(cst(o))]; }
show("optional, const", t129);
function t130(): any { let x: any = 1, m = 1; const o = { i: 4 }; const n: any = null, f: any = (v: any) => v; return [n?.a((inc as any)(x, say("e"))), n?.[(inc as any)(x, say("e"))], f?.((inc as any)(x, say("e")))]; }
show("optional, extra", t130);
function t131(): any { let x: any = 1, m = 1; const o = { i: 4 }; const n: any = null, f: any = (v: any) => v; return [n?.a(inc(x) + dec(o)), n?.[inc(x) + dec(o)], f?.(inc(x) + dec(o))]; }
show("optional, two", t131);
function t132(): any { let x: any = 1, m = 1; const o = { i: 4 }; const n: any = null, f: any = (v: any) => v; return [n?.a(inc(inc(x))), n?.[inc(inc(x))], f?.(inc(inc(x)))]; }
show("optional, nested", t132);
function t133(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of [inc(x), (say("i"), inc(x))]) r.push(v); return r; }
show("for of, any", t133);
function t134(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of [dec(o), (say("i"), dec(o))]) r.push(v); return r; }
show("for of, object", t134);
function t135(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of [pre(m), (say("i"), pre(m))]) r.push(v); return r; }
show("for of, written", t135);
function t136(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of [cst(o), (say("i"), cst(o))]) r.push(v); return r; }
show("for of, const", t136);
function t137(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of [(inc as any)(x, say("e")), (say("i"), (inc as any)(x, say("e")))]) r.push(v); return r; }
show("for of, extra", t137);
function t138(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of [inc(x) + dec(o), (say("i"), inc(x) + dec(o))]) r.push(v); return r; }
show("for of, two", t138);
function t139(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of [inc(inc(x)), (say("i"), inc(inc(x)))]) r.push(v); return r; }
show("for of, nested", t139);
function t140(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of (say("i"), x = 3, [inc(x)])) r.push(v); return r; }
show("for of comma, any", t140);
function t141(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of (say("i"), x = 3, [dec(o)])) r.push(v); return r; }
show("for of comma, object", t141);
function t142(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of (say("i"), x = 3, [pre(m)])) r.push(v); return r; }
show("for of comma, written", t142);
function t143(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of (say("i"), x = 3, [cst(o)])) r.push(v); return r; }
show("for of comma, const", t143);
function t144(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of (say("i"), x = 3, [(inc as any)(x, say("e"))])) r.push(v); return r; }
show("for of comma, extra", t144);
function t145(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of (say("i"), x = 3, [inc(x) + dec(o)])) r.push(v); return r; }
show("for of comma, two", t145);
function t146(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const v of (say("i"), x = 3, [inc(inc(x))])) r.push(v); return r; }
show("for of comma, nested", t146);
function t147(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const k in { ["k" + (inc(x))]: 1 }) r.push(k); return r; }
show("for in, any", t147);
function t148(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const k in { ["k" + (dec(o))]: 1 }) r.push(k); return r; }
show("for in, object", t148);
function t149(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const k in { ["k" + (pre(m))]: 1 }) r.push(k); return r; }
show("for in, written", t149);
function t150(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const k in { ["k" + (cst(o))]: 1 }) r.push(k); return r; }
show("for in, const", t150);
function t151(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const k in { ["k" + ((inc as any)(x, say("e")))]: 1 }) r.push(k); return r; }
show("for in, extra", t151);
function t152(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const k in { ["k" + (inc(x) + dec(o))]: 1 }) r.push(k); return r; }
show("for in, two", t152);
function t153(): any { let x: any = 1, m = 1; const o = { i: 4 }; const r: any[] = []; for (const k in { ["k" + (inc(inc(x)))]: 1 }) r.push(k); return r; }
show("for in, nested", t153);
function t154(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (3 as any) { case inc(x): return "first"; case (say("s"), inc(x)): return "second"; default: return "none"; } }
show("switch case, any", t154);
function t155(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (3 as any) { case dec(o): return "first"; case (say("s"), dec(o)): return "second"; default: return "none"; } }
show("switch case, object", t155);
function t156(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (3 as any) { case pre(m): return "first"; case (say("s"), pre(m)): return "second"; default: return "none"; } }
show("switch case, written", t156);
function t157(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (3 as any) { case cst(o): return "first"; case (say("s"), cst(o)): return "second"; default: return "none"; } }
show("switch case, const", t157);
function t158(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (3 as any) { case (inc as any)(x, say("e")): return "first"; case (say("s"), (inc as any)(x, say("e"))): return "second"; default: return "none"; } }
show("switch case, extra", t158);
function t159(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (3 as any) { case inc(x) + dec(o): return "first"; case (say("s"), inc(x) + dec(o)): return "second"; default: return "none"; } }
show("switch case, two", t159);
function t160(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (3 as any) { case inc(inc(x)): return "first"; case (say("s"), inc(inc(x))): return "second"; default: return "none"; } }
show("switch case, nested", t160);
function t161(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (inc(x)) { case 2: return "two"; case 3: return "three"; default: return "other"; } }
show("switch head, any", t161);
function t162(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (dec(o)) { case 2: return "two"; case 3: return "three"; default: return "other"; } }
show("switch head, object", t162);
function t163(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (pre(m)) { case 2: return "two"; case 3: return "three"; default: return "other"; } }
show("switch head, written", t163);
function t164(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (cst(o)) { case 2: return "two"; case 3: return "three"; default: return "other"; } }
show("switch head, const", t164);
function t165(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch ((inc as any)(x, say("e"))) { case 2: return "two"; case 3: return "three"; default: return "other"; } }
show("switch head, extra", t165);
function t166(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (inc(x) + dec(o)) { case 2: return "two"; case 3: return "three"; default: return "other"; } }
show("switch head, two", t166);
function t167(): any { let x: any = 1, m = 1; const o = { i: 4 }; switch (inc(inc(x))) { case 2: return "two"; case 3: return "three"; default: return "other"; } }
show("switch head, nested", t167);
function t168(): any { let x: any = 1, m = 1; const o = { i: 4 }; try { throw (say("t"), x = 5, inc(x)); } catch (e) { return ["caught", e]; } }
show("throw, any", t168);
function t169(): any { let x: any = 1, m = 1; const o = { i: 4 }; try { throw (say("t"), x = 5, dec(o)); } catch (e) { return ["caught", e]; } }
show("throw, object", t169);
function t170(): any { let x: any = 1, m = 1; const o = { i: 4 }; try { throw (say("t"), x = 5, pre(m)); } catch (e) { return ["caught", e]; } }
show("throw, written", t170);
function t171(): any { let x: any = 1, m = 1; const o = { i: 4 }; try { throw (say("t"), x = 5, cst(o)); } catch (e) { return ["caught", e]; } }
show("throw, const", t171);
function t172(): any { let x: any = 1, m = 1; const o = { i: 4 }; try { throw (say("t"), x = 5, (inc as any)(x, say("e"))); } catch (e) { return ["caught", e]; } }
show("throw, extra", t172);
function t173(): any { let x: any = 1, m = 1; const o = { i: 4 }; try { throw (say("t"), x = 5, inc(x) + dec(o)); } catch (e) { return ["caught", e]; } }
show("throw, two", t173);
function t174(): any { let x: any = 1, m = 1; const o = { i: 4 }; try { throw (say("t"), x = 5, inc(inc(x))); } catch (e) { return ["caught", e]; } }
show("throw, nested", t174);
function t175(): any { let x: any = 1, m = 1; const o = { i: 4 }; if (x < 0) throw inc(x); return x; }
show("throw taken, any", t175);
function t176(): any { let x: any = 1, m = 1; const o = { i: 4 }; if (x < 0) throw dec(o); return x; }
show("throw taken, object", t176);
function t177(): any { let x: any = 1, m = 1; const o = { i: 4 }; if (x < 0) throw pre(m); return x; }
show("throw taken, written", t177);
function t178(): any { let x: any = 1, m = 1; const o = { i: 4 }; if (x < 0) throw cst(o); return x; }
show("throw taken, const", t178);
function t179(): any { let x: any = 1, m = 1; const o = { i: 4 }; if (x < 0) throw (inc as any)(x, say("e")); return x; }
show("throw taken, extra", t179);
function t180(): any { let x: any = 1, m = 1; const o = { i: 4 }; if (x < 0) throw inc(x) + dec(o); return x; }
show("throw taken, two", t180);
function t181(): any { let x: any = 1, m = 1; const o = { i: 4 }; if (x < 0) throw inc(inc(x)); return x; }
show("throw taken, nested", t181);
function t182(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (...v: any[]) => v; return f(...[inc(x), 1], inc(x), ...(say("s"), [inc(x)])); }
show("spread arg, any", t182);
function t183(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (...v: any[]) => v; return f(...[dec(o), 1], dec(o), ...(say("s"), [dec(o)])); }
show("spread arg, object", t183);
function t184(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (...v: any[]) => v; return f(...[pre(m), 1], pre(m), ...(say("s"), [pre(m)])); }
show("spread arg, written", t184);
function t185(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (...v: any[]) => v; return f(...[cst(o), 1], cst(o), ...(say("s"), [cst(o)])); }
show("spread arg, const", t185);
function t186(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (...v: any[]) => v; return f(...[(inc as any)(x, say("e")), 1], (inc as any)(x, say("e")), ...(say("s"), [(inc as any)(x, say("e"))])); }
show("spread arg, extra", t186);
function t187(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (...v: any[]) => v; return f(...[inc(x) + dec(o), 1], inc(x) + dec(o), ...(say("s"), [inc(x) + dec(o)])); }
show("spread arg, two", t187);
function t188(): any { let x: any = 1, m = 1; const o = { i: 4 }; const f = (...v: any[]) => v; return f(...[inc(inc(x)), 1], inc(inc(x)), ...(say("s"), [inc(inc(x))])); }
show("spread arg, nested", t188);
function t189(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [...[inc(x)], inc(x), ...(say("s"), [inc(x)])]; }
show("spread array, any", t189);
function t190(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [...[dec(o)], dec(o), ...(say("s"), [dec(o)])]; }
show("spread array, object", t190);
function t191(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [...[pre(m)], pre(m), ...(say("s"), [pre(m)])]; }
show("spread array, written", t191);
function t192(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [...[cst(o)], cst(o), ...(say("s"), [cst(o)])]; }
show("spread array, const", t192);
function t193(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [...[(inc as any)(x, say("e"))], (inc as any)(x, say("e")), ...(say("s"), [(inc as any)(x, say("e"))])]; }
show("spread array, extra", t193);
function t194(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [...[inc(x) + dec(o)], inc(x) + dec(o), ...(say("s"), [inc(x) + dec(o)])]; }
show("spread array, two", t194);
function t195(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [...[inc(inc(x))], inc(inc(x)), ...(say("s"), [inc(inc(x))])]; }
show("spread array, nested", t195);
function t196(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { a: inc(x), ...{ b: inc(x) }, c: (say("s"), inc(x)) }; }
show("object spread, any", t196);
function t197(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { a: dec(o), ...{ b: dec(o) }, c: (say("s"), dec(o)) }; }
show("object spread, object", t197);
function t198(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { a: pre(m), ...{ b: pre(m) }, c: (say("s"), pre(m)) }; }
show("object spread, written", t198);
function t199(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { a: cst(o), ...{ b: cst(o) }, c: (say("s"), cst(o)) }; }
show("object spread, const", t199);
function t200(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { a: (inc as any)(x, say("e")), ...{ b: (inc as any)(x, say("e")) }, c: (say("s"), (inc as any)(x, say("e"))) }; }
show("object spread, extra", t200);
function t201(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { a: inc(x) + dec(o), ...{ b: inc(x) + dec(o) }, c: (say("s"), inc(x) + dec(o)) }; }
show("object spread, two", t201);
function t202(): any { let x: any = 1, m = 1; const o = { i: 4 }; return { a: inc(inc(x)), ...{ b: inc(inc(x)) }, c: (say("s"), inc(inc(x))) }; }
show("object spread, nested", t202);
function t203(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { v: any; constructor(v: any, w: any) { this.v = [v, w]; } } return new A(inc(x), (say("n"), inc(x))); }
show("new, any", t203);
function t204(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { v: any; constructor(v: any, w: any) { this.v = [v, w]; } } return new A(dec(o), (say("n"), dec(o))); }
show("new, object", t204);
function t205(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { v: any; constructor(v: any, w: any) { this.v = [v, w]; } } return new A(pre(m), (say("n"), pre(m))); }
show("new, written", t205);
function t206(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { v: any; constructor(v: any, w: any) { this.v = [v, w]; } } return new A(cst(o), (say("n"), cst(o))); }
show("new, const", t206);
function t207(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { v: any; constructor(v: any, w: any) { this.v = [v, w]; } } return new A((inc as any)(x, say("e")), (say("n"), (inc as any)(x, say("e")))); }
show("new, extra", t207);
function t208(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { v: any; constructor(v: any, w: any) { this.v = [v, w]; } } return new A(inc(x) + dec(o), (say("n"), inc(x) + dec(o))); }
show("new, two", t208);
function t209(): any { let x: any = 1, m = 1; const o = { i: 4 }; class A { v: any; constructor(v: any, w: any) { this.v = [v, w]; } } return new A(inc(inc(x)), (say("n"), inc(inc(x)))); }
show("new, nested", t209);
function t210(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [-(inc(x)), !(inc(x)), typeof inc(x), void (inc(x))]; }
show("unary, any", t210);
function t211(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [-(dec(o)), !(dec(o)), typeof dec(o), void (dec(o))]; }
show("unary, object", t211);
function t212(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [-(pre(m)), !(pre(m)), typeof pre(m), void (pre(m))]; }
show("unary, written", t212);
function t213(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [-(cst(o)), !(cst(o)), typeof cst(o), void (cst(o))]; }
show("unary, const", t213);
function t214(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [-((inc as any)(x, say("e"))), !((inc as any)(x, say("e"))), typeof (inc as any)(x, say("e")), void ((inc as any)(x, say("e")))]; }
show("unary, extra", t214);
function t215(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [-(inc(x) + dec(o)), !(inc(x) + dec(o)), typeof inc(x) + dec(o), void (inc(x) + dec(o))]; }
show("unary, two", t215);
function t216(): any { let x: any = 1, m = 1; const o = { i: 4 }; return [-(inc(inc(x))), !(inc(inc(x))), typeof inc(inc(x)), void (inc(inc(x)))]; }
show("unary, nested", t216);
function t217(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 10; a += inc(x); a -= (say("c"), inc(x)); return a; }
show("compound, any", t217);
function t218(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 10; a += dec(o); a -= (say("c"), dec(o)); return a; }
show("compound, object", t218);
function t219(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 10; a += pre(m); a -= (say("c"), pre(m)); return a; }
show("compound, written", t219);
function t220(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 10; a += cst(o); a -= (say("c"), cst(o)); return a; }
show("compound, const", t220);
function t221(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 10; a += (inc as any)(x, say("e")); a -= (say("c"), (inc as any)(x, say("e"))); return a; }
show("compound, extra", t221);
function t222(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 10; a += inc(x) + dec(o); a -= (say("c"), inc(x) + dec(o)); return a; }
show("compound, two", t222);
function t223(): any { let x: any = 1, m = 1; const o = { i: 4 }; let a: any = 10; a += inc(inc(x)); a -= (say("c"), inc(inc(x))); return a; }
show("compound, nested", t223);
function t224(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 3; r.push(inc(x))) n++; return r; }
show("update in for, any", t224);
function t225(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 3; r.push(dec(o))) n++; return r; }
show("update in for, object", t225);
function t226(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 3; r.push(pre(m))) n++; return r; }
show("update in for, written", t226);
function t227(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 3; r.push(cst(o))) n++; return r; }
show("update in for, const", t227);
function t228(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 3; r.push((inc as any)(x, say("e")))) n++; return r; }
show("update in for, extra", t228);
function t229(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 3; r.push(inc(x) + dec(o))) n++; return r; }
show("update in for, two", t229);
function t230(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 3; r.push(inc(inc(x)))) n++; return r; }
show("update in for, nested", t230);
function t231(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 4; r.push(n % 2 ? inc(x) : 0)) n++; return r; }
show("update cond, any", t231);
function t232(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 4; r.push(n % 2 ? dec(o) : 0)) n++; return r; }
show("update cond, object", t232);
function t233(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 4; r.push(n % 2 ? pre(m) : 0)) n++; return r; }
show("update cond, written", t233);
function t234(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 4; r.push(n % 2 ? cst(o) : 0)) n++; return r; }
show("update cond, const", t234);
function t235(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 4; r.push(n % 2 ? (inc as any)(x, say("e")) : 0)) n++; return r; }
show("update cond, extra", t235);
function t236(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 4; r.push(n % 2 ? inc(x) + dec(o) : 0)) n++; return r; }
show("update cond, two", t236);
function t237(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any[] = []; for (; n < 4; r.push(n % 2 ? inc(inc(x)) : 0)) n++; return r; }
show("update cond, nested", t237);
function t238(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any = 0; for (; n < 4; r = (n % 2 && inc(x)) || r) n++; return [n, r]; }
show("update and, any", t238);
function t239(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any = 0; for (; n < 4; r = (n % 2 && dec(o)) || r) n++; return [n, r]; }
show("update and, object", t239);
function t240(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any = 0; for (; n < 4; r = (n % 2 && pre(m)) || r) n++; return [n, r]; }
show("update and, written", t240);
function t241(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any = 0; for (; n < 4; r = (n % 2 && cst(o)) || r) n++; return [n, r]; }
show("update and, const", t241);
function t242(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any = 0; for (; n < 4; r = (n % 2 && (inc as any)(x, say("e"))) || r) n++; return [n, r]; }
show("update and, extra", t242);
function t243(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any = 0; for (; n < 4; r = (n % 2 && inc(x) + dec(o)) || r) n++; return [n, r]; }
show("update and, two", t243);
function t244(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r: any = 0; for (; n < 4; r = (n % 2 && inc(inc(x))) || r) n++; return [n, r]; }
show("update and, nested", t244);
function t245(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r = ""; for (; n < 3; r += `${inc(x)};`) n++; return r; }
show("update template, any", t245);
function t246(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r = ""; for (; n < 3; r += `${dec(o)};`) n++; return r; }
show("update template, object", t246);
function t247(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r = ""; for (; n < 3; r += `${pre(m)};`) n++; return r; }
show("update template, written", t247);
function t248(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r = ""; for (; n < 3; r += `${cst(o)};`) n++; return r; }
show("update template, const", t248);
function t249(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r = ""; for (; n < 3; r += `${(inc as any)(x, say("e"))};`) n++; return r; }
show("update template, extra", t249);
function t250(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r = ""; for (; n < 3; r += `${inc(x) + dec(o)};`) n++; return r; }
show("update template, two", t250);
function t251(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0, r = ""; for (; n < 3; r += `${inc(inc(x))};`) n++; return r; }
show("update template, nested", t251);
function t252(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; const r: any[] = []; for (; n < 3; r.push(() => inc(x))) n++; return r.map((f) => f()); }
show("update closure, any", t252);
function t253(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; const r: any[] = []; for (; n < 3; r.push(() => dec(o))) n++; return r.map((f) => f()); }
show("update closure, object", t253);
function t254(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; const r: any[] = []; for (; n < 3; r.push(() => pre(m))) n++; return r.map((f) => f()); }
show("update closure, written", t254);
function t255(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; const r: any[] = []; for (; n < 3; r.push(() => cst(o))) n++; return r.map((f) => f()); }
show("update closure, const", t255);
function t256(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; const r: any[] = []; for (; n < 3; r.push(() => (inc as any)(x, say("e")))) n++; return r.map((f) => f()); }
show("update closure, extra", t256);
function t257(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; const r: any[] = []; for (; n < 3; r.push(() => inc(x) + dec(o))) n++; return r.map((f) => f()); }
show("update closure, two", t257);
function t258(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; const r: any[] = []; for (; n < 3; r.push(() => inc(inc(x)))) n++; return r.map((f) => f()); }
show("update closure, nested", t258);
function t259(): any { let x: any = 1, m = 1; const o = { i: 4 }; function* g() { yield inc(x); yield (say("y"), x = 5, inc(x)); return inc(x); } return [...g()]; }
show("yield, any", t259);
function t260(): any { let x: any = 1, m = 1; const o = { i: 4 }; function* g() { yield dec(o); yield (say("y"), x = 5, dec(o)); return dec(o); } return [...g()]; }
show("yield, object", t260);
function t261(): any { let x: any = 1, m = 1; const o = { i: 4 }; function* g() { yield pre(m); yield (say("y"), x = 5, pre(m)); return pre(m); } return [...g()]; }
show("yield, written", t261);
function t262(): any { let x: any = 1, m = 1; const o = { i: 4 }; function* g() { yield cst(o); yield (say("y"), x = 5, cst(o)); return cst(o); } return [...g()]; }
show("yield, const", t262);
function t263(): any { let x: any = 1, m = 1; const o = { i: 4 }; function* g() { yield (inc as any)(x, say("e")); yield (say("y"), x = 5, (inc as any)(x, say("e"))); return (inc as any)(x, say("e")); } return [...g()]; }
show("yield, extra", t263);
function t264(): any { let x: any = 1, m = 1; const o = { i: 4 }; function* g() { yield inc(x) + dec(o); yield (say("y"), x = 5, inc(x) + dec(o)); return inc(x) + dec(o); } return [...g()]; }
show("yield, two", t264);
function t265(): any { let x: any = 1, m = 1; const o = { i: 4 }; function* g() { yield inc(inc(x)); yield (say("y"), x = 5, inc(inc(x))); return inc(inc(x)); } return [...g()]; }
show("yield, nested", t265);
function t266(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t = { get v() { return (say("g"), inc(x)); } }; return [t.v, t.v]; }
show("getter, any", t266);
function t267(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t = { get v() { return (say("g"), dec(o)); } }; return [t.v, t.v]; }
show("getter, object", t267);
function t268(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t = { get v() { return (say("g"), pre(m)); } }; return [t.v, t.v]; }
show("getter, written", t268);
function t269(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t = { get v() { return (say("g"), cst(o)); } }; return [t.v, t.v]; }
show("getter, const", t269);
function t270(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t = { get v() { return (say("g"), (inc as any)(x, say("e"))); } }; return [t.v, t.v]; }
show("getter, extra", t270);
function t271(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t = { get v() { return (say("g"), inc(x) + dec(o)); } }; return [t.v, t.v]; }
show("getter, two", t271);
function t272(): any { let x: any = 1, m = 1; const o = { i: 4 }; const t = { get v() { return (say("g"), inc(inc(x))); } }; return [t.v, t.v]; }
show("getter, nested", t272);
function t273(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; do { n++; } while ((inc(x)) < 6 && n < 9 && (x++, true)); return n; }
show("do while, any", t273);
function t274(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; do { n++; } while ((dec(o)) < 6 && n < 9 && (x++, true)); return n; }
show("do while, object", t274);
function t275(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; do { n++; } while ((pre(m)) < 6 && n < 9 && (x++, true)); return n; }
show("do while, written", t275);
function t276(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; do { n++; } while ((cst(o)) < 6 && n < 9 && (x++, true)); return n; }
show("do while, const", t276);
function t277(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; do { n++; } while (((inc as any)(x, say("e"))) < 6 && n < 9 && (x++, true)); return n; }
show("do while, extra", t277);
function t278(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; do { n++; } while ((inc(x) + dec(o)) < 6 && n < 9 && (x++, true)); return n; }
show("do while, two", t278);
function t279(): any { let x: any = 1, m = 1; const o = { i: 4 }; let n = 0; do { n++; } while ((inc(inc(x))) < 6 && n < 9 && (x++, true)); return n; }
show("do while, nested", t279);
