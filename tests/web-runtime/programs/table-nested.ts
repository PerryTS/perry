import { App, Button, Table, Text, VStack, tableGetSelectedRow, tableSetOnRowSelect, tableUpdateRowCount } from "perry/ui"

let shrink = false
const reloading = Table(3, 1, row => {
    if (shrink && row === 0) {
        shrink = false
        tableUpdateRowCount(reloading, 1)
    }
    return Text(`item ${row}`)
})

let inner: any
const outer = Table(2, 1, row => {
    if (row === 0) return Text("outer 0")
    inner = Table(3, 1, i => Text(`inner ${i}`))
    tableSetOnRowSelect(inner, i => console.log(`inner ${i}`))
    return inner
})
tableSetOnRowSelect(outer, row => console.log(`outer ${row}`))

App({
    title: "nested", width: 400, height: 500,
    body: VStack(8, [
        reloading,
        outer,
        Button("shrink", () => {
            shrink = true
            tableUpdateRowCount(reloading, 3)
        }),
        Button("report", () => console.log(`selected ${tableGetSelectedRow(outer)} ${tableGetSelectedRow(inner)}`)),
    ]),
})
