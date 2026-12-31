//! A list argument of a `perry/tui` widget can hold any value at run time; one
//! that is no array gives an empty widget.

#[path = "support/program.rs"]
mod program;
use program::compile_and_run;

#[test]
fn a_widget_list_that_is_no_array_is_empty() {
    let stdout = compile_and_run(
        tempfile::tempdir().expect("tempdir").path(),
        &[],
        r#"
import { Box, Table, Tabs, Text } from "perry/tui";
for (const text of ['"abcde"', '"abcdefgh"', "5", "5000000000", "1.1", "-2.5e-310", "2.5e-310", "{}", "[1]"]) {
  const d: any = JSON.parse(text);
  Box(d);
  Box([d]);
  Box({}, d);
  Table({ headers: d, rows: [["a"]], selected: 0 });
  Table({ headers: ["a"], rows: d, selected: 0 });
  Table({ headers: ["a"], rows: [d], selected: 0 });
  Tabs({ tabs: d, active: 0, body: [Text("a")] });
  Tabs({ tabs: ["a"], active: 0, body: d });
  Tabs({ tabs: ["a"], active: 0, body: [d] });
  console.log(text);
}
"#,
    );
    assert_eq!(stdout.lines().count(), 9, "{stdout}");
}
