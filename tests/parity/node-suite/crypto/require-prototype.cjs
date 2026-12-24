const crypto = require("node:crypto");
console.log(crypto.__proto__ === Object.prototype, Object.getPrototypeOf(crypto) === crypto.__proto__);
console.log(Object.hasOwn(crypto, "__proto__"), "__proto__" in crypto);
