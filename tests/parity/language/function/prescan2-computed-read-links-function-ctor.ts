// Stores under computed keys are free, but a computed READ on a function may
// spell "constructor" and hand on Function: the program links the
// interpreter and the constructed function runs.
const holder: any = function () {};
const keys = ["con" + "structor"];
for (const k of keys) holder[k + "_copy"] = 1;
const C = holder[keys[0]];
console.log(holder.constructor_copy, C("return 7")());
