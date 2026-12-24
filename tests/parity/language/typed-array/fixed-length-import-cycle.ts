// The loops of a module in an import cycle run before the other module made
// the arrays it exports.
import { log, run, tick } from "./fixtures/fixed-length-cycle/log.ts";
import { first } from "./fixtures/fixed-length-cycle/owner.ts";
import * as user from "./fixtures/fixed-length-cycle/user.ts";
run("pages read late", user.pages_read);
run("pages store late", user.pages_store);
run("pages add late", user.pages_add);
run("pages mixed late", user.pages_mixed);
run("pages heldRead late", user.pages_heldRead);
run("pages heldStore late", user.pages_heldStore);
run("pages heldAdd late", user.pages_heldAdd);
run("table read late", user.table_read);
run("table store late", user.table_store);
run("table add late", user.table_add);
run("table mixed late", user.table_mixed);
run("table heldRead late", user.table_heldRead);
run("table heldStore late", user.table_heldStore);
run("table heldAdd late", user.table_heldAdd);
run("first", first);
console.log(log.join("\n"));
