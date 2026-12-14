const user = require("./after_user.ts");
exports.run = (o) => user.afterRead(o);
