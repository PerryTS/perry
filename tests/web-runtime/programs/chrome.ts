import {
    App, Text, Button, VStack, TextField, Window, Link,
    menuCreate, menuAddItem, menuAddItemWithShortcut, menuAddSeparator, menuAddSubmenu, menuClear,
    menuBarCreate, menuBarAddMenu, menuBarAttach, widgetSetContextMenu,
    toolbarCreate, toolbarAddItem, toolbarAttach,
    alert, alertWithButtons, openFileDialog, openFileDialogData, openFolderDialog, saveFileDialog,
    sheetCreate, sheetPresent, sheetDismiss,
    textfieldSetString, textfieldGetString,
    routerNavigate, routerOnChange, routerCurrentPath,
    onActivate, onTerminate, appSetTimer, clipboardRead, clipboardWrite,
} from "perry/ui"

onActivate(() => console.log("activate"))
onTerminate(() => console.log("terminate"))
routerOnChange((path: string) => console.log("route=" + path))

const bar = menuBarCreate()
const file = menuCreate()
menuAddItemWithShortcut(file, "stale", "s", () => console.log("stale"))
const old = menuCreate()
menuAddItemWithShortcut(old, "old", "k", () => console.log("old"))
menuAddSubmenu(file, "Old", old)
menuClear(file)
menuAddItemWithShortcut(file, "Save", "s", () => console.log("menu save"))
menuAddSeparator(file)
const more = menuCreate()
menuAddItem(more, "Deep", () => console.log("menu deep"))
menuAddSubmenu(file, "More", more)
menuBarAddMenu(bar, "File", file)
menuBarAttach(bar)

const target = Text("context target")
const context = menuCreate()
menuAddItem(context, "Copy", () => console.log("context copy"))
widgetSetContextMenu(target, context)

const tools = toolbarCreate()
toolbarAddItem(tools, "play", "Run", () => console.log("tool run"))
toolbarAddItem(tools, "play", "Twice", () => console.log("tool twice"))

const win = Window("Tools", 300, 200)
win.setBody(Text("window body"))
win.onFocusLost(() => console.log("focus lost"))
const inner = toolbarCreate()
toolbarAddItem(inner, "inner", "Inner", () => console.log("tool inner"))
const replaced = toolbarCreate()
toolbarAddItem(replaced, "replaced", "Replaced", () => console.log("tool replaced"))
toolbarAttach(replaced, win)
toolbarAttach(inner, win)
toolbarAttach(tools, 0)

let sheet: any
const sheetBody = VStack(8, [Text("sheet body"), Button("dismiss", () => sheetDismiss(sheet))])
sheet = sheetCreate(sheetBody, 320, 200)

const field = TextField("field", () => {})

let ticks = 0
appSetTimer(20, () => {
    ticks++
    if (ticks === 3) console.log("ticked")
})

App({
    title: "chrome",
    width: 600,
    height: 500,
    body: VStack(8, [
        target,
        field,
        Button("fill", () => textfieldSetString(field, "filled")),
        Button("read", () => console.log("field=" + textfieldGetString(field))),
        Button("show", () => win.show()),
        Button("hide", () => win.hide()),
        Button("sheet", () => sheetPresent(sheet)),
        Button("alert", () => alert("Title", "Message")),
        Button("confirm", () => alertWithButtons("Sure?", "No undo", ["Cancel", "Delete"],
            index => console.log("choice=" + index))),
        Button("open", () => openFileDialog(path => console.log(`open=[${path}]`))),
        Button("data", () => openFileDialogData("text/plain", (name, url) => console.log(`data=[${name}|${url}]`))),
        Button("folder", () => openFolderDialog(path => console.log(`folder=[${path}]`))),
        Button("save", () => saveFileDialog(path => console.log(`save=[${path}]`), "untitled", "txt")),
        Button("copy", () => clipboardWrite("kept")),
        Button("paste", () => console.log("pasted=" + clipboardRead())),
        Button("navigate", () => routerNavigate("/next?q=1")),
        Button("path", () => console.log("path=" + routerCurrentPath())),
        Link("about", "/about"),
    ]),
})
