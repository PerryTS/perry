const F = Function.prototype.bind;
let y = F.bind(F, F);
for (let i = 0; i < 4; i++) { y = y(F, F); }
console.log(typeof y);
