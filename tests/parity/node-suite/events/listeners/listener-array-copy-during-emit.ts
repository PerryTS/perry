import { EventEmitter } from "node:events";
import { IncomingMessage } from "node:http";
import assert from "node:assert/strict";

for (const method of ["on", "prependListener"] as const) {
    const emitter = new EventEmitter();
    const events = new IncomingMessage();
    emitter._events = events;
    const visited: string[] = [];
    let registered = false;
    function later() { visited.push("later"); }
    function register() {
        visited.push("register");
        if (!registered) {
            registered = true;
            emitter[method]("socket", later);
        }
    }
    function second() { visited.push("second"); }

    emitter.on("socket", register);
    emitter.on("socket", second);
    const original = events.socket;
    let installed = original;
    let gets = 0;
    const setterLengths: number[] = [];
    Object.defineProperty(events, "socket", {
        configurable: true,
        get() { ++gets; return installed; },
        set(value) { setterLengths.push(value.length); installed = value; },
    });

    assert.equal(emitter.emit("socket"), true);
    assert.deepEqual(visited, ["register", "second"]);
    assert.equal(gets, 2);
    assert.deepEqual(setterLengths, [2]);
    assert.notEqual(installed, original);
    assert.deepEqual(Array.from(original), [register, second]);
    visited.length = 0;
    emitter.emit("socket");
    assert.deepEqual(visited, method === "on" ? ["register", "second", "later"] : ["later", "register", "second"]);

    installed = [second, second, second, second];
    const alias = installed;
    gets = 0;
    emitter[method]("socket", later);
    assert.deepEqual(setterLengths, [2]);
    assert.equal(gets, 1);
    assert.equal(alias.length, 5);
    assert.equal(alias[method === "on" ? 4 : 0], later);
    console.log(method, "ordinary and active listener arrays");
}

for (const [register, insert] of [["on", "push"], ["prependListener", "unshift"]] as const) {
    const emitter = new EventEmitter();
    let reads = 0;
    let sets = 0;
    let calls = 0;
    function callback() {}
    const container = {
        length: 0,
        [insert](value) {
            assert.equal(this, container);
            assert.equal(value, callback);
            ++calls;
        },
    };
    Object.defineProperty(emitter._events, "socket", {
        get() { ++reads; return container; },
        set() { ++sets; },
    });
    emitter[register]("socket", callback);
    assert.deepEqual([reads, calls, sets], [1, 1, 0]);
}

{
    const ee = new EventEmitter();
    function cb() {}
    const survivor = { remaining: true };
    const seen: string[] = [];
    const list = {
        0: survivor, 1: { listener: cb }, length: 2,
        pop() { seen.push("pop"); --this.length; },
    };
    Object.defineProperty(ee._events, "value", {
        get() { seen.push("get"); return list; },
        set(value) { assert.equal(value, survivor); seen.push("set"); },
    });
    ee.removeListener("value", cb);
    assert.deepEqual(seen, ["get", "pop", "set"]);
}

{
    const ee = new EventEmitter();
    ee._eventsCount = 1n;
    function cb() {}
    ee.on("event", cb);
    assert.equal(ee._eventsCount, 2n);
    assert.throws(() => ee.removeListener("event", cb), TypeError);
    assert.equal(ee._events.event, cb);
}

{
    const ee = new EventEmitter();
    let calls = 0;
    let lengthReads = 0;
    ee._events.event = {
        0() { ++calls; },
        get length() { ++lengthReads; return 1; },
    };
    assert.equal(ee.emit("event"), true);
    assert.deepEqual([calls, lengthReads], [1, 2]);
}

{
    const ee = new EventEmitter();
    let reads = 0;
    let assigned;
    Object.defineProperty(ee, "_events", {
        get() { ++reads; return undefined; },
        set(value) { assigned = value; },
    });
    function cb() {}
    ee.on("event", cb);
    assert.equal(reads, 1);
    assert.equal(assigned.event, cb);
    assert.equal(ee._eventsCount, 1);
}

// A callable Proxy in the live event map selects the function pair arm.
{
    const ee: any = new EventEmitter();
    let sets = 0;
    let pushes = 0;
    const previous = new Proxy(function previous() {}, {
        get(target, key, receiver) {
            if (key === 'push') return () => { pushes++; };
            return Reflect.get(target, key, receiver);
        },
    });
    Object.defineProperty(ee._events, 'socket', {
        get() { return previous; },
        set(value) { sets++; },
    });
    ee.on('socket', () => {});
    if (sets !== 1 || pushes !== 0) throw new Error('callable proxy registration');
}

{
    const ee = new EventEmitter();
    function cb() {}
    ee.once("x", cb);
    const wrapper = ee.rawListeners("x")[0];
    assert.deepEqual(Object.keys(wrapper), ["listener"]);
    assert.deepEqual(Reflect.ownKeys(wrapper), ["length", "name", "prototype", "listener"]);
    assert.equal(wrapper.name, "wrapper");
    assert.equal(wrapper.length, 0);
    assert.equal(wrapper.listener, cb);
}

for (const [outer, inner] of [["once", "on"], ["prependOnceListener", "prependListener"]] as const) {
    const ee: any = new EventEmitter();
    function cb() {}
    let gets = 0;
    let calls = 0;
    Object.defineProperty(ee, inner, {
        get() {
            gets++;
            return function (this: any, event: string, wrapper: any) {
                calls++;
                assert.equal(this, ee);
                assert.equal(event, "socket");
                assert.equal(typeof wrapper, "function");
                assert.equal(wrapper.listener, cb);
                return 17;
            };
        },
    });
    assert.equal(ee[outer]("socket", cb), ee);
    assert.equal(gets, 1);
    assert.equal(calls, 1);
}

{
    const trace: string[] = [];
    let reads = 0;
    const list = {
        push() { trace.push("push"); },
        get length() { trace.push("length"); return 2 + reads++; },
        get warned() { trace.push("warned?"); return false; },
        set warned(value) { assert.equal(value, true); trace.push("warned!"); },
    };
    const max = {
        valueOf() { trace.push("number"); return 1; },
        toString() { trace.push("string"); return "1"; },
    };
    const ee = new EventEmitter();
    ee._events.socket = list;
    ee._maxListeners = max;
    const original = process.emitWarning;
    try {
        process.emitWarning = (w) => {
            assert.equal(w.emitter, ee);
            assert.equal(w.type, "socket");
            assert.equal(w.count, 4);
            assert.ok(w.message.includes("3 socket listeners"));
            trace.push("warning");
        };
        ee.on("socket", () => {});
    } finally {
        process.emitWarning = original;
    }
    assert.deepEqual(trace, ["push", "number", "length", "number", "warned?", "warned!", "length", "string", "length", "warning"]);
}

{
    class Child extends EventEmitter {}
    const original = Object.getOwnPropertyDescriptor(EventEmitter, 'init');
    const seen: any[] = [];
    function initializer() { throw new Error('call override was bypassed'); }
    initializer.call = function (receiver, option) {
        seen.push([this === initializer, Object.getPrototypeOf(receiver) === (option === 1 ? EventEmitter.prototype : Child.prototype), Reflect.ownKeys(receiver).length, option]);
        receiver.token = option;
        return {};
    };
    try {
        Object.defineProperty(EventEmitter, 'init', { get() { seen.push('get'); return initializer; }, configurable: true });
        const direct = new EventEmitter(1);
        const child = new Child(2);
        assert.deepEqual(seen, ['get', [true, true, 0, 1], 'get', [true, true, 0, 2]]);
        assert.deepEqual(Reflect.ownKeys(direct), ['token']);
        assert.deepEqual(Reflect.ownKeys(child), ['token']);
    } finally { Object.defineProperty(EventEmitter, 'init', original); }
}

{
    const ctor: any = EventEmitter;
    const receiver = Object.create(ctor.prototype);
    assert.equal(ctor.init.call(receiver), undefined);
    assert.equal(Object.getPrototypeOf(receiver._events), null);
    assert.equal(Object.hasOwn(ctor, "_events"), false);
    assert.equal(ctor.init(), undefined);
    assert.equal(Object.hasOwn(ctor, "_events"), true);
    assert.equal(Object.getPrototypeOf(ctor._events), null);
    assert.equal(ctor._eventsCount, 0);
}
