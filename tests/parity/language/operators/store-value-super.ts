let seen: any;
let calls = 0;
function collect() {
    const values = [];
    for (let i = 0; i < 2048; i++) values.push({ i });
    if (typeof gc === "function") gc();
    calls += values.length;
}
class Parent {
    set named(v: any) { collect(); seen = v; }
}
class Child extends Parent {
    put(key: any, value: any) {
        const result = (super[key] = value);
        console.log(calls, result === seen, result === value, result.id);
    }
}
new Child().put({ toString() { collect(); return "named"; } }, { id: 17 });
