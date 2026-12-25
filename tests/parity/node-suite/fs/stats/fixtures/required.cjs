exports.mtime = (path) => require("fs").statSync(path).mtime;
