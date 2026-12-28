# Table

`Table` shows rows and columns with headers, and the user can select rows. It works on **macOS, Windows,
Android and the web**. On iOS, Linux, tvOS, visionOS and watchOS it is not supported and stays empty; use
a [`LazyVStack`](layout.md#lazyvstack) there.

```ts
{{#include ../../examples/ui/table/snippets.ts:complete-example}}
```

`Table(rows, columns, render)` calls `render(row, column)` for each cell. It returns a widget, so a cell
can hold an image or a button too.

macOS and Windows create a cell when it comes into view. Android and the web create all of them at once,
so keep tables short there.

## Rows that change

After your data changes, call `tableUpdateRowCount(table, rows)`.

## Sorting and several selected rows

```typescript,no-test
import {
  tableSetOnSortChange, tableSetAllowsMultipleSelection, tableUpdateRowCount,
  tableGetSelectedRowsCount, tableGetSelectedRowAt,
} from "perry/ui";

tableSetOnSortChange(table, (column, ascending) => {
  sortUsers(column, ascending);
  tableUpdateRowCount(table, users.length);
});

tableSetAllowsMultipleSelection(table, 1);
for (let i = 0; i < tableGetSelectedRowsCount(table); i++) {
  console.log(users[tableGetSelectedRowAt(table, i)].name);
}
```

A click on a header calls the function; sorting the data is up to you.

`tableSetFilterText` and `tableGetFilterText` only store a text. To filter, choose the rows yourself and
call `tableUpdateRowCount`.

## All functions

| Function | What it does |
|---|---|
| `tableSetColumnHeader(table, column, title)` | Title of a column |
| `tableSetColumnWidth(table, column, width)` | Width of a column |
| `tableUpdateRowCount(table, rows)` | New number of rows |
| `tableSetOnRowSelect(table, cb)` | Runs when the user selects a row |
| `tableGetSelectedRow(table)` | The selected row, or -1 |
| `tableSetOnSortChange(table, cb)` | Runs on a click on a header |
| `tableSetAllowsMultipleSelection(table, flag)` | `1` allows several rows |
| `tableGetSelectedRowsCount(table)`, `tableGetSelectedRowAt(table, i)` | The selected rows |
