function key() { return "own"; }
function invoke(fn, obj) { return fn.call(obj, key()); }
const obj = {own: 17};
const holder = Object.create({hasOwnProperty: Object.prototype.hasOwnProperty});
console.log(invoke(holder.hasOwnProperty, obj));
function get(k) { return this[k]; }
console.log(invoke(get, obj));
const bound = get.bind({own: 23});
console.log(invoke(bound, obj));
console.log(Reflect.apply(holder.hasOwnProperty, obj, ["own"]));
console.log(Reflect.apply(Function.prototype.call, get, [obj, "own"]));

const replacement = Object.create(Function.prototype);
Object.defineProperty(replacement, "call", {
    get() {
        console.log("inherited getter", this === get);
        return function(receiver, k) { return receiver[k] + 1; };
    }
});
Object.setPrototypeOf(get, replacement);
console.log(invoke(get, obj));
Object.setPrototypeOf(get, Function.prototype);
console.log(invoke(get, obj));

function install() {
    get.call = function() { return 31; };
    return "own";
}
console.log(get.call(obj, install()));
console.log(invoke(get, obj));
delete get.call;
console.log(invoke(get, obj));
