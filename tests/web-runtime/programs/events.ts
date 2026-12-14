import {
    App, Text, Button, VStack, TextField,
    widgetSetOnClick, widgetSetOnHover, widgetSetOnDoubleClick,
    addKeyboardShortcut, registerGlobalHotkey,
    onKeyDown, onKeyUp, onAppKeyDown, onAppKeyUp, focus, blur, isKeyDown, currentModifiers,
    textfieldFocus, textfieldBlurAll, textfieldSetOnSubmit, textfieldSetOnFocus,
    clipboardRead, clipboardWrite,
} from "perry/ui"

// Neither a gesture nor a grant: the read must not hold the program up.
console.log("startup=" + clipboardRead())

const label = Text("clickable")
widgetSetOnClick(label, () => console.log("label"))

const hover = Text("hover me")
widgetSetOnHover(hover, (inside: boolean) => console.log("hover=" + inside))

const double = Text("double me")
widgetSetOnDoubleClick(double, () => console.log("double"))

addKeyboardShortcut("k", 1, () => console.log("primary+k"))
addKeyboardShortcut("k", 3, () => console.log("primary+shift+k"))
registerGlobalHotkey("g", 0, () => console.log("global"))

onAppKeyDown((key, modifiers, repeat) =>
    console.log(`app down ${key === 1} ${modifiers} ${repeat} held=${isKeyDown(1)}/${currentModifiers()}`))
onAppKeyUp((key, modifiers) => console.log(`app up ${key === 1} ${modifiers} held=${isKeyDown(1)}`))
onKeyDown(label, key => console.log(`label down ${key === 2}`))
onKeyUp(label, key => console.log(`label up ${key === 2}`))

const field = TextField("field", () => {})
textfieldSetOnSubmit(field, () => console.log("submit"))
textfieldSetOnFocus(field, () => console.log("focused"))

App({
    title: "events",
    width: 400,
    height: 300,
    body: VStack(8, [
        label,
        hover,
        double,
        field,
        Button("route", () => focus(label)),
        Button("unroute", () => blur(label)),
        Button("focus field", () => textfieldFocus(field)),
        Button("blur field", () => textfieldBlurAll()),
        Button("copy", () => clipboardWrite("copied 🐟")),
        Button("paste", () => console.log("paste=" + clipboardRead())),
    ]),
})
