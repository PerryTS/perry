// A call has its own new.target: undefined for a plain [[Call]], the target for
// its own [[Construct]]. A plain call made inside a constructor body never sees
// the enclosing construction's new.target, whichever path constructed it.
import { performance } from "node:perf_hooks";

function plain(): any {
    return new.target;
}
const plainExpr = function (): any {
    return new.target;
};
function* gen(): any {
    yield new.target;
}
async function asyncFn(): Promise<any> {
    return new.target;
}
function show(v: any): string {
    return v === undefined ? "undefined" : typeof v === "function" ? v.name : String(v);
}

class Inner {
    nt: string;
    constructor() {
        this.nt = show(new.target);
    }
}

class C {
    out: string[] = [];
    field = show(new.target);
    fieldCall = show(plain());
    constructor() {
        this.out.push("plain " + show(plain()));
        this.out.push("expr " + show(plainExpr()));
        this.out.push("call " + show(plain.call(this)));
        this.out.push("apply " + show(Reflect.apply(plain, this, [])));
        this.out.push("method " + show(this.m()));
        this.out.push("gen " + show(gen().next().value));
        this.out.push("arrow " + show((() => new.target)()));
        this.out.push("new plain " + show(new (plain as any)()));
        this.out.push("inner " + new Inner().nt);
        this.out.push("own after " + show(new.target));
        asyncFn().then((v) => console.log("async in C", show(v)));
    }
    m(): any {
        return new.target;
    }
}

class D extends C {
    constructor() {
        super();
        this.out.push("D plain " + show(plain()));
        this.out.push("D own " + show(new.target));
    }
}

function F(this: any) {
    this.plain = show(plain());
    this.own = show(new.target);
    this.arrow = show((() => new.target)());
    this.method = show({ m() { return new.target; } }.m());
}
function G() {}
function Base(this: any) {
    this.baseOwn = show(new.target);
    this.basePlain = show(plain());
}
class Sub extends (Base as any) {
    constructor() {
        super();
    }
}

function report(label: string, o: any) {
    console.log(label, JSON.stringify(o));
}

const m: Record<string, any> = { C, D, F, Sub, plain, plainExpr };
const k = (name: string) => (process.argv.length > 99 ? "X" : name);

report("static C", new C());
report("dynamic C", new m[k("C")]());
report("static D", new D());
report("dynamic D", new m[k("D")]());
report("reflect C", Reflect.construct(C, []));
report("reflect C/D", Reflect.construct(C, [], D));
report("static F", new (F as any)());
report("dynamic F", new m[k("F")]());
report("reflect F/G", Reflect.construct(F, [], G));
report("bound F", new (F.bind(null) as any)());
report("static Sub", new Sub());
report("dynamic Sub", new m[k("Sub")]());
console.log("new plain", new (plain as any)() === plain);
console.log(
    "new plainExpr",
    new (plainExpr as any)() === plainExpr,
    new m[k("plainExpr")]() === plainExpr,
    Reflect.construct(plainExpr, [], G) === G,
);
console.log("dynamic new plain", new m[k("plain")]() === plain);
console.log("reflect plain/G", Reflect.construct(plain, [], G) === G);
console.log("top plain", show(plain()));

// A constructor that throws mid-body leaves no new.target behind.
class Thrower {
    constructor() {
        plain();
        throw new Error("boom");
    }
}
try {
    new Thrower();
} catch (e) {
    console.log("caught", (e as Error).message);
}
m.Thrower = Thrower;
try {
    new m[k("Thrower")]();
} catch (e) {
    console.log("caught dynamic", (e as Error).message);
}
console.log("after throw", show(plain()));

// A timerified function called plainly inside a constructor is a plain call.
const timed = performance.timerify(function timedFn(this: any) {
    return new.target;
});
class UsesTimerify {
    r = "";
    constructor() {
        this.r = show(timed.call({}));
    }
}
m.UsesTimerify = UsesTimerify;
console.log("timerify", new m[k("UsesTimerify")]().r, show(new (timed as any)()));

// Temporal constructors are [[Construct]]-only, even called from a constructor.
class UsesTemporal {
    r: string;
    constructor() {
        try {
            (Temporal as any).PlainDate(2020, 1, 1);
            this.r = "no throw";
        } catch (e) {
            this.r = (e as Error).constructor.name;
        }
    }
}
m.UsesTemporal = UsesTemporal;
console.log("temporal", new m[k("UsesTemporal")]().r);
const BoundPlainDate = (Temporal as any).PlainDate.bind(null, 2020);
console.log("temporal bound", String(new BoundPlainDate(1, 2)), String(Reflect.construct(BoundPlainDate, [3, 4])));

// A Temporal subclass's super call is the parent's [[Construct]].
class ExplicitDate extends (Temporal as any).PlainDate {
    constructor(y: number, mo: number, d: number) {
        super(y, mo, d);
    }
}
class SpreadDate extends (Temporal as any).PlainDate {
    constructor(...a: number[]) {
        super(...a);
    }
}
class ImplicitDate extends (Temporal as any).PlainDate {}
for (const make of [
    () => new ExplicitDate(2020, 1, 2),
    () => new SpreadDate(2020, 3, 4),
    () => new ImplicitDate(2020, 5, 6),
]) {
    try {
        const d = make();
        console.log("temporal subclass", d instanceof (Temporal as any).PlainDate, d.constructor.name);
    } catch (e) {
        console.log("temporal subclass", (e as Error).constructor.name);
    }
}

// An async arrow keeps the enclosing new.target across an await.
const awaited: Promise<string>[] = [];
function AwaitsK(this: any) {
    awaited.push((async () => { await null; return "awaits K " + show(new.target); })());
}
class AwaitsD {
    constructor() {
        awaited.push((async (x: any = new.target) => { await 0; return "awaits D " + show(x) + " " + show(new.target); })());
    }
}
new (AwaitsK as any)();
new AwaitsD();
(AwaitsK as any)();
Promise.all(awaited).then((r) => console.log(r.join(" | ")));
