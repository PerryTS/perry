// A module that throws while it is in a cycle runs again at the next
// `require`, and the module that requires it back keeps the exports it got.
for (const name of ["same", "other"]) {
  try {
    if (name === "same") require("./fixtures/require_back/rerun_same_lib.cjs");
    else require("./fixtures/require_back/rerun_other_lib.cjs");
  } catch (error) {
    console.log(name, "caught", error.message);
  }
}
{
  const again = require("./fixtures/require_back/rerun_same_lib.cjs");
  const back = require("./fixtures/require_back/rerun_same_back.cjs");
  console.log("same", again.run, again.done, again.back, back.seen, back.lib() === again, back.lib().run);
}
{
  const again = require("./fixtures/require_back/rerun_other_lib.cjs");
  const back = require("./fixtures/require_back/rerun_other_back.cjs");
  console.log("other", again.value, again.only(), again.back, back.seen);
  console.log("other", back.lib() === again, back.lib().value, typeof back.lib().only, back.lib().first);
}
