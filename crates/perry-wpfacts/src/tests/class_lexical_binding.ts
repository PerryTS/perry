let assigned;
const replace = () => { assigned = (BaseClass1 = Replacement); };
const wrapInHotClass1 = (clazz, hot) => {
    return !hot ? clazz.get() : createWrapper(clazz, BaseClass1);
};
function createWrapper(clazz, base) { return base; }
class BaseClass1 {
    static probe() { return 1; }
    static assignedProbe() { return this; }
    static innerProbe() { return 1; }
    static self() { return BaseClass1; }
    static capture() { return () => BaseClass1; }
}
class Replacement {
    static probe() { return 2; }
    static assignedProbe() { return this; }
    static innerProbe() { return 2; }
}
const original = BaseClass1;
const clazz = { get: () => original };
const captured = original.capture();
const before = wrapInHotClass1(clazz, true);
console.log(before === original && before.probe() === 1);
replace();
const after = wrapInHotClass1(clazz, true);
console.log(after === Replacement && after.probe() === 2 && assigned.assignedProbe() === Replacement);
console.log(original.self().innerProbe() === 1, captured().innerProbe() === 1);
