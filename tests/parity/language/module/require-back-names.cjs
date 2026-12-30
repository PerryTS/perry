// A module that is required back while it runs, where every specifier is a
// literal: two packages that require each other by name, a cycle through an
// ES module, `module.require`, and two files.
const show = (name, lib, back) => console.log(name, back.seen, back.late(), lib.y);

show("packages", require("./fixtures/require_back/names_a.cjs"), require("./fixtures/require_back/names_b.cjs"));
show("es module", require("./fixtures/require_back/esm_lib.cjs"), require("./fixtures/require_back/esm_back.cjs"));
show("module.require", require("./fixtures/require_back/member_lib.cjs"), require("./fixtures/require_back/member_back.cjs"));
show("files", require("./fixtures/require_back/files_lib.cjs"), require("./fixtures/require_back/files_back.cjs"));
