exports.x = 1; const own = require.cache[__filename]; exports.require = "text"; own.require("./stored_back.cjs"); exports.y = 2;
