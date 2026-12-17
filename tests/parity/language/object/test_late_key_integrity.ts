// A late key's store must respect what happened to the object between its birth
// and the add: integrity levels, a new prototype, an accessor, a delete.
function small(n: any): any {
    return { name: n, event: "press" };
}
function big(n: number): any {
    let s = 0;
    for (let i = 0; i < n; i++) {
        if (i % 3 === 0) s += i;
        else if (i % 5 === 0) s -= 1;
        else s ^= i;
    }
    const o: any = { name: s, event: s > 0 ? "press" : "release" };
    if (s > 1e9) return null;
    return o;
}
function tell(tag: string, o: any, err: string): void {
    console.log(tag, err, "mouse" in o, Object.keys(o).join(), JSON.stringify(o), Object.isFrozen(o), Object.isSealed(o), Object.isExtensible(o));
}
const freezeAlias = Object.freeze;
function indirect(o: any): void {
    Object.freeze(o);
}

function t1(v: any): void {
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy literal prevent", item, err);
}

function t2(v: any): void {
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.seal(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy literal seal", item, err);
}

function t3(v: any): void {
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.freeze(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy literal freeze", item, err);
}

function t4(v: any): void {
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Reflect.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy literal reflect", item, err);
}

function t5(v: any): void {
    let err = "none";
    const item: any = { name: "n", event: "press" };
    freezeAlias(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy literal alias", item, err);
}

function t6(v: any): void {
    let err = "none";
    const item: any = { name: "n", event: "press" };
    indirect(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy literal indirect", item, err);
}

function t7(v: any): void {
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.setPrototypeOf(item, { set mouse(v: any) { console.log("setter got", v); } });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy literal proto setter", item, err);
}

function t8(v: any): void {
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.setPrototypeOf(item, Object.freeze({ mouse: 0 }));
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy literal proto readonly", item, err);
}

function t9(v: any): void {
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.defineProperty(item, "mouse", { set(v: any) { console.log("own setter got", v); }, configurable: true, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy literal own accessor", item, err);
}

function t10(v: any): void {
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.defineProperty(item, "mouse", { value: 0, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy literal own readonly", item, err);
}

function t11(v: any): void {
    let err = "none";
    const item: any = small("i");
    Object.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy inlined prevent", item, err);
}

function t12(v: any): void {
    let err = "none";
    const item: any = small("i");
    Object.seal(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy inlined seal", item, err);
}

function t13(v: any): void {
    let err = "none";
    const item: any = small("i");
    Object.freeze(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy inlined freeze", item, err);
}

function t14(v: any): void {
    let err = "none";
    const item: any = small("i");
    Reflect.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy inlined reflect", item, err);
}

function t15(v: any): void {
    let err = "none";
    const item: any = small("i");
    freezeAlias(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy inlined alias", item, err);
}

function t16(v: any): void {
    let err = "none";
    const item: any = small("i");
    indirect(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy inlined indirect", item, err);
}

function t17(v: any): void {
    let err = "none";
    const item: any = small("i");
    Object.setPrototypeOf(item, { set mouse(v: any) { console.log("setter got", v); } });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy inlined proto setter", item, err);
}

function t18(v: any): void {
    let err = "none";
    const item: any = small("i");
    Object.setPrototypeOf(item, Object.freeze({ mouse: 0 }));
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy inlined proto readonly", item, err);
}

function t19(v: any): void {
    let err = "none";
    const item: any = small("i");
    Object.defineProperty(item, "mouse", { set(v: any) { console.log("own setter got", v); }, configurable: true, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy inlined own accessor", item, err);
}

function t20(v: any): void {
    let err = "none";
    const item: any = small("i");
    Object.defineProperty(item, "mouse", { value: 0, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy inlined own readonly", item, err);
}

function t21(v: any): void {
    let err = "none";
    const item: any = big(40);
    Object.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy outlined prevent", item, err);
}

function t22(v: any): void {
    let err = "none";
    const item: any = big(40);
    Object.seal(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy outlined seal", item, err);
}

function t23(v: any): void {
    let err = "none";
    const item: any = big(40);
    Object.freeze(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy outlined freeze", item, err);
}

function t24(v: any): void {
    let err = "none";
    const item: any = big(40);
    Reflect.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy outlined reflect", item, err);
}

function t25(v: any): void {
    let err = "none";
    const item: any = big(40);
    freezeAlias(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy outlined alias", item, err);
}

function t26(v: any): void {
    let err = "none";
    const item: any = big(40);
    indirect(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy outlined indirect", item, err);
}

function t27(v: any): void {
    let err = "none";
    const item: any = big(40);
    Object.setPrototypeOf(item, { set mouse(v: any) { console.log("setter got", v); } });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy outlined proto setter", item, err);
}

function t28(v: any): void {
    let err = "none";
    const item: any = big(40);
    Object.setPrototypeOf(item, Object.freeze({ mouse: 0 }));
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy outlined proto readonly", item, err);
}

function t29(v: any): void {
    let err = "none";
    const item: any = big(40);
    Object.defineProperty(item, "mouse", { set(v: any) { console.log("own setter got", v); }, configurable: true, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy outlined own accessor", item, err);
}

function t30(v: any): void {
    let err = "none";
    const item: any = big(40);
    Object.defineProperty(item, "mouse", { value: 0, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("sloppy outlined own readonly", item, err);
}

function t31(v: any): void {
    "use strict";
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict literal prevent", item, err);
}

function t32(v: any): void {
    "use strict";
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.seal(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict literal seal", item, err);
}

function t33(v: any): void {
    "use strict";
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.freeze(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict literal freeze", item, err);
}

function t34(v: any): void {
    "use strict";
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Reflect.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict literal reflect", item, err);
}

function t35(v: any): void {
    "use strict";
    let err = "none";
    const item: any = { name: "n", event: "press" };
    freezeAlias(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict literal alias", item, err);
}

function t36(v: any): void {
    "use strict";
    let err = "none";
    const item: any = { name: "n", event: "press" };
    indirect(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict literal indirect", item, err);
}

function t37(v: any): void {
    "use strict";
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.setPrototypeOf(item, { set mouse(v: any) { console.log("setter got", v); } });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict literal proto setter", item, err);
}

function t38(v: any): void {
    "use strict";
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.setPrototypeOf(item, Object.freeze({ mouse: 0 }));
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict literal proto readonly", item, err);
}

function t39(v: any): void {
    "use strict";
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.defineProperty(item, "mouse", { set(v: any) { console.log("own setter got", v); }, configurable: true, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict literal own accessor", item, err);
}

function t40(v: any): void {
    "use strict";
    let err = "none";
    const item: any = { name: "n", event: "press" };
    Object.defineProperty(item, "mouse", { value: 0, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict literal own readonly", item, err);
}

function t41(v: any): void {
    "use strict";
    let err = "none";
    const item: any = small("i");
    Object.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict inlined prevent", item, err);
}

function t42(v: any): void {
    "use strict";
    let err = "none";
    const item: any = small("i");
    Object.seal(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict inlined seal", item, err);
}

function t43(v: any): void {
    "use strict";
    let err = "none";
    const item: any = small("i");
    Object.freeze(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict inlined freeze", item, err);
}

function t44(v: any): void {
    "use strict";
    let err = "none";
    const item: any = small("i");
    Reflect.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict inlined reflect", item, err);
}

function t45(v: any): void {
    "use strict";
    let err = "none";
    const item: any = small("i");
    freezeAlias(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict inlined alias", item, err);
}

function t46(v: any): void {
    "use strict";
    let err = "none";
    const item: any = small("i");
    indirect(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict inlined indirect", item, err);
}

function t47(v: any): void {
    "use strict";
    let err = "none";
    const item: any = small("i");
    Object.setPrototypeOf(item, { set mouse(v: any) { console.log("setter got", v); } });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict inlined proto setter", item, err);
}

function t48(v: any): void {
    "use strict";
    let err = "none";
    const item: any = small("i");
    Object.setPrototypeOf(item, Object.freeze({ mouse: 0 }));
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict inlined proto readonly", item, err);
}

function t49(v: any): void {
    "use strict";
    let err = "none";
    const item: any = small("i");
    Object.defineProperty(item, "mouse", { set(v: any) { console.log("own setter got", v); }, configurable: true, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict inlined own accessor", item, err);
}

function t50(v: any): void {
    "use strict";
    let err = "none";
    const item: any = small("i");
    Object.defineProperty(item, "mouse", { value: 0, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict inlined own readonly", item, err);
}

function t51(v: any): void {
    "use strict";
    let err = "none";
    const item: any = big(40);
    Object.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict outlined prevent", item, err);
}

function t52(v: any): void {
    "use strict";
    let err = "none";
    const item: any = big(40);
    Object.seal(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict outlined seal", item, err);
}

function t53(v: any): void {
    "use strict";
    let err = "none";
    const item: any = big(40);
    Object.freeze(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict outlined freeze", item, err);
}

function t54(v: any): void {
    "use strict";
    let err = "none";
    const item: any = big(40);
    Reflect.preventExtensions(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict outlined reflect", item, err);
}

function t55(v: any): void {
    "use strict";
    let err = "none";
    const item: any = big(40);
    freezeAlias(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict outlined alias", item, err);
}

function t56(v: any): void {
    "use strict";
    let err = "none";
    const item: any = big(40);
    indirect(item);
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict outlined indirect", item, err);
}

function t57(v: any): void {
    "use strict";
    let err = "none";
    const item: any = big(40);
    Object.setPrototypeOf(item, { set mouse(v: any) { console.log("setter got", v); } });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict outlined proto setter", item, err);
}

function t58(v: any): void {
    "use strict";
    let err = "none";
    const item: any = big(40);
    Object.setPrototypeOf(item, Object.freeze({ mouse: 0 }));
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict outlined proto readonly", item, err);
}

function t59(v: any): void {
    "use strict";
    let err = "none";
    const item: any = big(40);
    Object.defineProperty(item, "mouse", { set(v: any) { console.log("own setter got", v); }, configurable: true, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict outlined own accessor", item, err);
}

function t60(v: any): void {
    "use strict";
    let err = "none";
    const item: any = big(40);
    Object.defineProperty(item, "mouse", { value: 0, enumerable: true });
    try {
        item.mouse = v;
    } catch (e) {
        err = (e as Error).constructor.name;
    }
    tell("strict outlined own readonly", item, err);
}

t1(1);
t2(2);
t3(3);
t4(4);
t5(5);
t6(6);
t7(7);
t8(8);
t9(9);
t10(10);
t11(11);
t12(12);
t13(13);
t14(14);
t15(15);
t16(16);
t17(17);
t18(18);
t19(19);
t20(20);
t21(21);
t22(22);
t23(23);
t24(24);
t25(25);
t26(26);
t27(27);
t28(28);
t29(29);
t30(30);
t31(31);
t32(32);
t33(33);
t34(34);
t35(35);
t36(36);
t37(37);
t38(38);
t39(39);
t40(40);
t41(41);
t42(42);
t43(43);
t44(44);
t45(45);
t46(46);
t47(47);
t48(48);
t49(49);
t50(50);
t51(51);
t52(52);
t53(53);
t54(54);
t55(55);
t56(56);
t57(57);
t58(58);
t59(59);
t60(60);


// Only the second round is frozen.
function rounds(): void {
    for (let i = 0; i < 3; i++) {
        const item: any = { name: i, event: "press" };
        if (i === 1) Object.freeze(item);
        item.mouse = i;
        tell("round " + i, item, "none");
    }
}
rounds();

// Delete and add again; a key the layout does not name, before the late one.
function again(): any {
    const item: any = { name: "r", event: "press" };
    item.mouse = 1;
    delete item.mouse;
    const gone = item.mouse;
    item.mouse = 2;
    console.log("again", gone, item.mouse);
    return item;
}
tell("again", again(), "none");
function otherFirst(k: string): any {
    const item: any = { name: "o", event: "press" };
    item[k] = 0;
    item.mouse = 3;
    return item;
}
tell("other first", otherFirst("zzz"), "none");
tell("other same", otherFirst("mouse"), "none");
function otherNamed(): any {
    const item: any = small("q");
    item.unusual_key_seen_once = 0;
    item.mouse = 3;
    return item;
}
tell("other named", otherNamed(), "none");
const r = otherFirst("zzz");
delete r.mouse;
delete r.zzz;
r.mouse = 4;
r.zzz = 5;
tell("other after delete", r, "none");
