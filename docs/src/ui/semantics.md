# Cross-Platform Semantics

perry/ui renders each system's native controls. Behaviour, defaults and layout
policy are the same everywhere; pixels are not, and each toolkit does its own
layout. Where platforms differ, the canonical behaviour is the documented
contract, and otherwise what macOS does.

The **Known deviations** column lists backends that do not yet meet the rule.
They are bugs to fix, not behaviour to rely on. The list comes from reading the
source, not from running it, and may be incomplete.

Paths are relative to `crates/`. `<p>` stands for a platform, as in
`perry-ui-<p>/src/state.rs`. "Web" means the DOM code shared by `--target web`
and `--target web-legacy`, in `perry/src/commands/compile/run_pipeline/ui_dom.js`.

| Rule | Canonical behaviour | Source | Known deviations (to be fixed) |
|---|---|---|---|
| Truthiness of bound values | Visibility and toggle bindings follow JavaScript truthiness: `true` and non-empty strings are truthy. | [web state](web-state.md) (visibility); `perry-ui/src/binding.rs` | None known. |
| Callback argument types | `TextField` passes a string, `Toggle` a boolean, `Slider` a number, `Picker` an index number. | [State](state.md#binding-inputs-to-state) | `Toggle` passes `1`/`0` on Windows (`perry-ui-windows/src/widgets/toggle.rs:107`) and watchOS (`perry-ui-watchos/src/tree.rs:586`). The visionOS `Toggle` is a static label and never calls `onChange` (`perry-ui-visionos/src/widgets/toggle.rs:40`). |
| Labels bound to state | A string shows as is. A whole number shows without a decimal point; other finite numbers show in decimal form. | [web state](web-state.md); `perry-ui/src/binding.rs` | None known. |
| Order on `state.set` | Bound widgets, text fields included, update before `onChange` listeners run. | `perry-ui/src/reactive/update.rs` (`state_set`) | Text fields update after the listeners on GTK4, Windows and Android (`NativeOps::textfield.after_callbacks` in each backend's `state.rs`). |
| `ForEach` rebuild | The list rebuilds during `state.set`, before `onChange` listeners. | `perry-ui/src/reactive/update.rs` (`state_set`) | iOS postpones the rebuild while a system modal is up (`NativeOps::defer_foreach` in `perry-ui-ios/src/state.rs`). |
| Binding coverage | Every state binding in [State](state.md) works on every target, except the keyed `ForEach` form on the web targets. `stateBindSlider` and `stateBindToggle` apply later writes only, not the value at bind time. | [State](state.md) | watchOS has no text-field binding (`perry-ui-watchos/src/state.rs`). `web-runtime` has no multi-state text binding (`perry-runtime/src/web_state.rs`). |
| Stack cross-axis default | `VStack` children align to the leading edge; `HStack` children are centred vertically. | `perry-ui-macos/src/widgets/vstack.rs:27`, `hstack.rs:20` | `VStack` stretches its children on iOS, tvOS and visionOS (`perry-ui-ios/src/widgets/vstack.rs:40`) and on Web (flex default, `ui_dom.js`). Windows stretches children of both stacks (`perry-ui-windows/src/layout.rs:196`). |
| Stack insets | `VStackWithInsets` / `HStackWithInsets` insets are inner padding, the same as `setPadding`. | [Layout](layout.md#stacks-with-built-in-padding) | GTK4 applies them as outer margins (`perry-ui-gtk4/src/widgets/vstack.rs:15`, `hstack.rs:15`). |
| Font weight | `textSetFontWeight` takes Apple's scale: regular `0`, medium `0.23`, semibold `0.3`, bold `0.4`, heavy `0.56`, black `0.62`; light weights are negative. | [web DOM](web-dom.md); `perry-ui-macos/src/widgets/text.rs:262` | GTK4 is bold only from `0.5` (`perry-ui-gtk4/src/widgets/text.rs:72`). Windows treats anything below `0.45` as regular (`perry-ui-windows/src/widgets/text.rs:320`). watchOS truncates the value to an integer `1`–`9` scale, so these weights render regular (`perry-ui-watchos/swift/PerryWatchApp.swift:459`). |
| Colour alpha | The alpha channel of an RGBA colour is applied. | [Widgets](widgets.md#text); `perry-ui-macos/src/widgets/text.rs:217` | Text colour drops alpha on GTK4 (`perry-ui-gtk4/src/widgets/text.rs:36`) and Windows (`perry-ui-windows/src/widgets/text.rs:266`). |
| Slider value | The value is a continuous double with no fixed step. | `perry-ui-macos/src/widgets/slider.rs:75` | Android rounds to `0.01` steps (`perry-ui-android/src/widgets/slider.rs:47`). Windows has 1000 steps over the range (`perry-ui-windows/src/widgets/slider.rs:51`). iOS and tvOS narrow to 32-bit float (`perry-ui-ios/src/widgets/slider.rs:67`, `perry-ui-tvos/src/widgets/slider.rs:43`). |
| Enabled | `widgetSetEnabled(w, 0)` disables a control and `1` enables it. It does not change the opacity the program set. | [Widgets](widgets.md#common-widget-helpers) | Web sets and clears the element's opacity (`ui_dom.js`, `perry_ui_set_enabled`). |
| Hidden | `widgetSetHidden(w, 1)` hides a widget, which still takes its space in a stack. `stackSetDetachesHidden(stack, 1)` collapses it. | [Layout](layout.md#detaching-hidden-views) | Every backend collapses a hidden widget by default: macOS never turns AppKit's `detachesHiddenViews` off (`perry-ui-macos/src/widgets/mod.rs:303`), iOS (`-ios/src/widgets/mod.rs:202`), tvOS (`-tvos/src/widgets/mod.rs:97`), visionOS (`-visionos/src/widgets/mod.rs:226`), watchOS (`perry-ui-watchos/swift/PerryWatchApp.swift:195`), GTK4 (`perry-ui-gtk4/src/widgets/mod.rs:69`), Android (`View.GONE`, `perry-ui-android/src/widgets/mod.rs:132`), Windows (`perry-ui-windows/src/layout.rs:77`), `--target web` (`perry-codegen-wasm/src/wasm_runtime.js:4468`) and `web-runtime` (`perry/src/commands/compile/run_pipeline/web-dom.js:88`). |
| Layering | `ZStack` puts its children on top of each other, back to front, each filling the stack. | [Layout](layout.md#zstack); `perry-ui-macos/src/widgets/zstack.rs` | `--target web` places them side by side (`perry-codegen-wasm/src/wasm_runtime.js`, `perry_ui_zstack_create`). |
| Gradient direction | `widgetSetBackgroundGradient` runs top to bottom for a direction below `0.5` and left to right for any other. | `perry-ui-macos/src/widgets/mod.rs` (`set_background_gradient`) | `--target web-legacy` runs left to right only for exactly `1` (`wasm_runtime.js`). |
| Gradient angle | A `gradient` style option's `angle` is a CSS angle: `0` runs bottom to top, `90` left to right, `180` top to bottom, `270` right to left; any finite angle is valid, and a non-finite one runs top to bottom. | [Styling](styling.md#background-gradient); `perry-runtime/src/ui_gradient.rs` | Only `--target web` draws the exact angle (`perry-runtime/src/web_ui/mod.rs`). Every other target draws the nearest of the four directions through `widgetSetBackgroundGradient`, a diagonal taking the next one clockwise. `--target web-legacy` still reads the angle as a direction. |
| Fixed size | `widgetSetWidth` and `widgetSetHeight` fix that axis. A fixed width replaces a `widgetSetMaxWidth` cap. | [Widgets](widgets.md#common-widget-helpers); `perry-ui-macos/src/widgets/mod.rs` (`set_width`) | `--target web` lets a fixed height shrink and keeps the centring of an earlier cap (`wasm_runtime.js`). |
| Widget release | Detaching a widget (removing it from its parent, clearing the parent, or replacing a `ScrollView`'s content) releases neither the widget nor its callbacks: the handle stays valid and can be added again with working controls. Only destroying a widget would release it, and no API does that, so a widget lives as long as the program. | `perry-ui-macos/src/widgets/mod.rs` (`WIDGETS`, `remove_child`, `clear_children`); `perry-ui-gtk4/src/widgets/mod.rs` | On Android, clearing the root body after startup discards every widget created after it (`perry-ui-android/src/widgets/mod.rs`, `clear_children`). |

## Not yet verified or decided

- **Containers:** whether disabling or hiding a container affects its children
  is not specified.
- **Labels:** the text shown for booleans, objects, non-finite numbers and very
  large or very small numbers is not specified.
- **Stack defaults and slider precision on other toolkits:** Android and GTK4
  set no explicit default cross-axis alignment, and GTK4's slider rounding
  depends on the toolkit. Neither has been checked by running a program.
