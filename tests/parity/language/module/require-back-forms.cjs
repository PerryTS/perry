// A module that is required back while it runs, where the way to `require` is
// next to a harmless form of the same code: a property named `require` that is
// read and not only written, `module` before it is overwritten, and an
// accessor of the record that hands on what it is called on.
const show = (name, lib, back) => console.log(name, back.seen, back.late(), lib.y);

show("stored", require("./fixtures/require_back/stored_lib.cjs"), require("./fixtures/require_back/stored_back.cjs"));
show("early", require("./fixtures/require_back/early_lib.cjs"), require("./fixtures/require_back/early_back.cjs"));
show("getter", require("./fixtures/require_back/getter_lib.cjs"), require("./fixtures/require_back/getter_back.cjs"));
