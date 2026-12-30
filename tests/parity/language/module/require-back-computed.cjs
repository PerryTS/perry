// A module that is required back while it runs, where the cycle is closed by a
// specifier the code computes or by a `require` that leaves its call. The
// alias is what `require` returned: the exports as they stood then.

const show = (name, lib, back) => console.log(name, back.seen, back.late(), lib.y);

show("joined", require("./fixtures/require_back/joined_lib.cjs"), require("./fixtures/require_back/joined_back.cjs"));
show("template", require("./fixtures/require_back/template_lib.cjs"), require("./fixtures/require_back/template_back.cjs"));
show("path", require("./fixtures/require_back/path_lib.cjs"), require("./fixtures/require_back/path_back.cjs"));
show("third", require("./fixtures/require_back/third_lib.cjs"), require("./fixtures/require_back/third_back.cjs"));
show("package", require("./fixtures/require_back/package_lib.cjs"), require("./fixtures/require_back/package_back.cjs"));
show("argument", require("./fixtures/require_back/argument_lib.cjs"), require("./fixtures/require_back/argument_back.cjs"));
show("alias", require("./fixtures/require_back/alias_lib.cjs"), require("./fixtures/require_back/alias_back.cjs"));
show("created", require("./fixtures/require_back/created_lib.cjs"), require("./fixtures/require_back/created_back.cjs"));

// Every file of a folder, one of which reads the module that lists them.
const models = require("./fixtures/require_back/models/index.cjs");
// perry compiles only files the text names, so the folder member is named here too.
console.log("folder", models["back.cjs"], models.done, require("./fixtures/require_back/models/back.cjs"));

// Not in a cycle: the target is complete.
console.log("outside", require("./fixtures/require_back/outside_back.cjs").seen);
