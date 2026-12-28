# Widgets

A widget is a control of the system, such as a button or a text field. This page has the ones that
most apps need. [More widgets](more-widgets.md) has maps, charts, calendars and other special ones,
and [Layout](layout.md) shows how to arrange them.

A function creates a widget, and other functions change it:

```typescript,no-test
{{#include ../../examples/ui/widgets/button.ts}}
```

## Text

```typescript,no-test
{{#include ../../examples/ui/widgets/text.ts}}
```

A colour is four numbers from 0 to 1: red, green, blue and opacity. A text in a template literal
that reads `state.value` follows that [state](state.md).

Functions: `textSetString`, `textSetFontSize`, `textSetFontWeight`, `textSetFontFamily`,
`textSetColor`, `textSetWraps`, `textSetSelectable`.

## Button

`Button(title, onPress)`, as above.

Functions: `buttonSetTitle`, `buttonSetBordered`, `buttonSetTextColor`, `buttonSetImage`,
`buttonSetImagePosition`, `buttonSetContentTintColor`. `buttonSetImage(button, "doc.on.doc", 14)`
shows an SF Symbol and works on Apple systems. `buttonSetFontFamily` works on macOS only.

## TextField and SecureField

```typescript,no-test
{{#include ../../examples/ui/widgets/textfield.ts}}
```

`onChange` runs while the user types. `SecureField` is the same with hidden text, for passwords.

Functions: `textfieldSetString`, `textfieldFocus`, `textfieldSetOnSubmit`, `textfieldSetOnFocus`,
`textfieldSetNextKeyView`, `textfieldSetFontSize`, `textfieldSetTextColor`,
`textfieldSetBackgroundColor`, `textfieldSetBorderless`. Two more work in one place only:

- `textfieldSetInputType(field, "tel")` gives phones the right keyboard on the **web**. Also
  `"email"`, `"number"`, `"url"` and `"search"`.
- `textfieldSetSelectionRange(field, start, end)` selects text on **macOS**. With two equal numbers it
  places the cursor.

## TextArea

A text field with several lines. `textareaSetString` changes the text.

```typescript,no-test
{{#include ../../examples/ui/widgets/textarea.ts}}
```

## Label

`Label(text, field)` is the caption of a field. A screen reader then says it as the name of the
field. On the web a click on it moves to the field. On Windows and HarmonyOS it is only a text.

```typescript,no-test
const phone = TextField("0912 345 678", (value: string) => {});
VStack(4, [Label("Phone", phone), phone]);
```

## Toggle

```typescript,no-test
{{#include ../../examples/ui/widgets/toggle.ts}}
```

On visionOS it shows only its text and cannot be switched.

## Slider

```typescript,no-test
{{#include ../../examples/ui/widgets/slider.ts}}
```

## Picker, WheelPicker and RadioGroup {#picker}

Three ways to choose one of several texts. `onChange` gets the number of the choice, starting at 0.

```typescript,no-test
{{#include ../../examples/ui/widgets/picker.ts}}
```

| Widget | Looks like | Add a choice with |
|---|---|---|
| `Picker` | A drop-down list | `pickerAddItem` |
| `WheelPicker` | A wheel on iOS, visionOS, watchOS and Android; a list elsewhere | `wheelPickerAddItem` |
| `RadioGroup` | Radio buttons on the web; a picker elsewhere | `radioGroupAddItem` |

- `radioGroupGetSelected` returns -1 on the web and Windows until the user chooses, and 0 elsewhere.
- On tvOS a `RadioGroup` never calls `onChange`. On HarmonyOS it stays empty.
- On macOS, two choices with the same text become one.

## Images

| Function | Shows |
|---|---|
| `ImageFile(path)` | A file |
| `Image(url, alt)` | An image from the network, with a text for screen readers |
| `ImageSymbol(name)` | An SF Symbol on Apple systems; on the web the file `symbols/<name>.svg` that you put beside the page |

```typescript,no-test
{{#include ../../examples/ui/widgets/image_symbol.ts}}
```

Perry looks for a relative path in the resources of the app bundle on Apple systems, then beside the
program, then in the working directory. `imageSetSize` and `imageSetTint` change an image.

## ProgressView

```typescript,no-test
{{#include ../../examples/ui/widgets/progressview.ts}}
```

## Section and Disclosure {#sections}

`Section(title)` puts a title above a group of widgets. There is no `Form` widget.

```typescript,no-test
{{#include ../../examples/ui/widgets/sections.ts}}
```

`Disclosure(title)` is a section that the user can open and close. Only the web can do that; it starts
closed there. Everywhere else it is an ordinary `Section`.

- On macOS the widgets inside a section overlap. Use a `VStack` with a `Text` as the title there.
- On watchOS the title does not appear.
- On iOS, tvOS, visionOS and Android the title counts as the first child, so `widgetClearChildren`
  removes it.

## Functions for every widget {#common-widget-helpers}

| Function | What it does |
|---|---|
| `widgetSetWidth(w, n)`, `widgetSetHeight(w, n)` | Fix the size |
| `widgetSetEnabled(w, flag)` | `0` disables a control, `1` enables it |
| `widgetSetHidden(w, flag)` | `1` hides, `0` shows |
| `widgetSetOnClick(w, cb)`, `widgetSetOnHover(w, cb)`, `widgetSetOnDoubleClick(w, cb)` | See [Events](state.md#events) |
| `widgetSetTooltip(w, text)` | Text shown when the pointer rests on it, on desktop and web |
| `widgetSetContextMenu(w, menu)` | [Menu](menus.md) for a right click |

[Styling](styling.md) has colours, borders and padding, and [Layout](layout.md) the functions that add
and remove widgets.

## Screen readers

A button or text already tells a screen reader what it is. For other widgets:

| Function | What a screen reader gets |
|---|---|
| `widgetSetAccessibilityLabel(w, text)` | The name of the control. For a text field use [`Label`](#label) |
| `widgetSetAccessibilityRole(w, role)` | What it is: `"button"`, `"link"`, `"image"`, `"text"`, `"textfield"`, `"checkbox"`, `"radio"`, `"slider"`, `"list"` or `"group"` |
| `widgetSetAccessibilityValue(w, text)` | Its value, such as "3 of 5" |
| `widgetSetAccessibilityHint(w, text)` | An explanation, read after the name |
| `widgetSetAccessibilityHidden(w, flag)` | `1`: nothing, the widget is left out |
| `widgetSetAccessibilityIdentifier(w, id)` | Nothing; tests find the widget by it |
| `accessibilityAnnounce(text)` | A message, at once |

They work on macOS, iOS, tvOS, visionOS, Android and the web. On **Linux** only the name works, and
on **Windows, watchOS and HarmonyOS** none of them.
