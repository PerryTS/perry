import {
    App, Button, HStack, State, Table, Text, VStack,
    tableGetFilterText, tableGetSelectedRow, tableGetSelectedRowAt, tableGetSelectedRowsCount,
    tableSetAllowsMultipleSelection, tableSetColumnHeader, tableSetColumnWidth, tableSetFilterText,
    tableSetOnRowSelect, tableSetOnSortChange, tableUpdateRowCount,
} from "perry/ui"

const names = ["ann", "bob", "cat", "dan"]
const table = Table(3, 2, (row, col) => col === 0 ? Text(names[row]) : Button(`edit ${row}`, () => console.log(`edit ${row}`)))
tableSetColumnHeader(table, 0, "Name")
tableSetColumnHeader(table, 1, "Action")
tableSetColumnHeader(table, 9, "ignored")
tableSetColumnWidth(table, 0, 150)
console.log(`initial ${tableGetSelectedRow(table)} ${tableGetSelectedRowsCount(table)} ${tableGetSelectedRowAt(table, 0)}`)

tableSetOnRowSelect(table, row => console.log(`select ${row}`))
tableSetOnSortChange(table, (col, ascending) => console.log(`sort ${col} ${ascending}`))
tableSetFilterText(table, "né")
console.log(`filter ${tableGetFilterText(table)}`)

const report = () => {
    const rows = []
    for (let n = 0; n < tableGetSelectedRowsCount(table); n++) rows.push(tableGetSelectedRowAt(table, n))
    console.log(`selected ${tableGetSelectedRow(table)} of [${rows}]`)
}

App({
    title: "table", width: 500, height: 300,
    body: VStack(8, [
        table,
        HStack(8, [
            Button("report", report),
            Button("multi", () => tableSetAllowsMultipleSelection(table, 1)),
            Button("grow", () => tableUpdateRowCount(table, 4)),
            Button("shrink", () => tableUpdateRowCount(table, 1)),
        ]),
    ]),
})
