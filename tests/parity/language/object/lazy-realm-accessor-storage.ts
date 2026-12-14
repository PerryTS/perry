// Web storage accessor globals read before the program holds the realm
// global answer the same value as the reads through the global.
const s1 = sessionStorage;
const l1 = localStorage;
console.log("session stable:", s1 === sessionStorage, typeof s1.getItem);
s1.setItem("k", "v");
const g = globalThis as any;
console.log("session via global:", g.sessionStorage === s1, g.sessionStorage.getItem("k"));
console.log("local via global:", g.localStorage === l1);
