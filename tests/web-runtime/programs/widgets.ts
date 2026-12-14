// Layering, fixed size, gradient, scrolling and bound text inputs.
import {
    App, VStack, Text, Button, State, ZStack, ScrollView, scrollviewSetChild, SecureField, TextArea,
    widgetAddChild, widgetSetWidth, widgetSetHeight, widgetSetMaxWidth, widgetSetBackgroundColor,
    widgetSetBackgroundGradient, stateBindTextfield,
} from "perry/ui"

const notes = State("")
const secret = State("")

const layers = ZStack()
widgetAddChild(layers, Text("back"))
widgetAddChild(layers, Text("front"))

const sized = VStack(0, [Text("sized")])
widgetSetMaxWidth(sized, 200)
widgetSetWidth(sized, 300)
widgetSetHeight(sized, 80)
widgetSetBackgroundColor(sized, 0, 1, 0, 1)
widgetSetBackgroundGradient(sized, 1, 0, 0, 1, 0, 0, 1, 1, 0)

const scroll = ScrollView()
scrollviewSetChild(scroll, VStack(0, [Text("old")]))
const rows = VStack(0, [])
for (let i = 0; i < 30; i++) widgetAddChild(rows, Text(`row ${i}`))
scrollviewSetChild(scroll, rows)
widgetSetHeight(scroll, 60)

const field = SecureField("secret", (value: string) => secret.set(value))
const area = TextArea("notes", (value: string) => notes.set(value))
stateBindTextfield(secret, field)
stateBindTextfield(notes, area)

App({
    title: "probe",
    width: 400,
    height: 300,
    body: VStack(8, [
        layers, sized, scroll, field, area,
        Button("fill", () => notes.set("set by code")),
        Text(`notes=${notes.value}`),
        Text(`secret=${secret.value}`),
    ]),
})
