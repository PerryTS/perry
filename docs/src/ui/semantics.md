# Differences between platforms

The same program should behave the same everywhere, only its looks change with the system. This page lists where that
is not so yet. A row means: this is the rule, and these systems do something else. The list comes from reading
Perry's code, so it may miss a case.

Which widgets are missing on which system is in
[More widgets](more-widgets.md).

## State and events

| Rule | Where it is different |
|---|---|
| A `Toggle` calls `onChange` | visionOS: it shows only its text |
| Bound widgets change before the `onChange` listeners run | Linux, Windows, Android: a text field changes after them |
| `ForEach` makes its rows again at once | iOS: it waits while a system dialog is open |
| Every binding in [State](state.md) works | watchOS: not for text fields. Web: no `ForEach` with keys, and no text bound to several states |

`stateBindSlider` and `stateBindToggle` set the widget on the next change of the state, not at once.

## Layout

| Rule | Where it is different |
|---|---|
| A `VStack` places its children at the left edge | iOS, tvOS, visionOS, web and Windows: it makes them as wide as the stack |
| An `HStack` centres its children | Windows: it makes them as high as the stack |
| The insets of [`VStackWithInsets`](layout.md#stacks-with-built-in-padding) are inside the stack | Linux: they are outside |
| [`Section`](widgets.md#sections) places its children in a column | macOS: they overlap |
| `widgetSetEnabled` leaves the opacity alone | Web: it resets it |

## Look

| Rule | Where it is different |
|---|---|
| Font weights: regular `0`, medium `0.23`, semibold `0.3`, bold `0.4`, heavy `0.56`, black `0.62` | Linux: bold starts at `0.5`. Windows: below `0.45` is regular. watchOS: all of these are regular; it takes `1` to `9` |
| A [text colour](widgets.md#text) can be transparent | Linux, Windows: no |
| A [gradient](styling.md#background-gradient) takes any angle | All but the web: the nearest of four directions |
| A slider moves without steps | Windows: 1000 steps. Android: steps of 0.01 |

## Removed widgets

A widget that you remove from its container still exists, with its callbacks, and you can add it again. It lives as
long as the program. On Android, a program that empties the body of the window loses all widgets that it made after the
start.
