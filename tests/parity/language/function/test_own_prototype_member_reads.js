function members(p) {
    return [p.apply, p.bind, p.call];
}
const p = Function.prototype;
const original = members(p);
console.log(original[0].name, original[1].name, original[2].name);
const shadow = Object.create(p);
shadow.apply = "own apply";
shadow.bind = "own bind";
shadow.call = "own call";
let answer = members(shadow);
console.log(answer[0], answer[1], answer[2]);
delete shadow.call;
answer = members(shadow);
console.log(answer[2] === original[2]);
