// A computed require: the runtime loads the file itself (a .json) and
// caches it in a record of its own.
module.exports = (name) => require("./" + name);
