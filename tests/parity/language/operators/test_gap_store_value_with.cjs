let seen;
const obj = {
    set named(v) { seen = v; },
    get [Symbol.unscopables]() {
        if (typeof gc === "function") gc();
        return {};
    }
};
function put(bindings) {
    with (bindings) { return (named = { id: 33 }); }
}
const result = put(obj);
console.log(result === seen, result.id, seen.id);
