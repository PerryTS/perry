# HarmonyOS NEXT

Perry turns a `perry/ui` program into an app for Huawei's HarmonyOS NEXT. It works for simple screens: Perry reads the
widgets in your source and writes them as an ArkUI page, so **only what stands in the `App` call appears**. Widgets that your
program creates while it runs do not.

You need [DevEco Studio](https://developer.huawei.com/consumer/en/deveco-studio/) with the OpenHarmony SDK. If Perry does not
find the SDK, set `OHOS_SDK_HOME`. Perry does not publish its libraries for HarmonyOS. Build them once in a copy of Perry's source, of the same version, and
tell Perry where they are:

```bash
rustup target add aarch64-unknown-linux-ohos
cargo build --release -p perry-runtime-static -p perry-stdlib-static --target aarch64-unknown-linux-ohos
export PERRY_RUNTIME_DIR="$PWD/target/aarch64-unknown-linux-ohos/release"
```

## Example

```typescript,no-test
import { App, VStack, Text, Button, setText, showToast } from "perry/ui";

let count = 0;

App({
  title: "Counter",
  body: VStack([
    Text("Count: 0", "counter"),
    Button("+", () => {
      count++;
      setText("counter", `Count: ${count}`);
    }),
    Button("Notify", () => showToast(`Counter is ${count}`)),
  ]),
});
```

The second argument of `Text` is a name; `setText` changes the text with that name.

## Build, sign and install

```bash
perry setup harmonyos        # once: finds the debug certificate of DevEco Studio
perry compile app.ts --target harmonyos -o out/app.so
hdc install out/app.hap
```

DevEco Studio makes the certificate when you switch on automatic signing in a project. Without one, Perry writes
`app.unsigned.hap`, which a device refuses. In CI, pass the certificate with
[flags](../cli/flags.md#target).

If you prefer DevEco Studio, copy these files into a project there and run it:

| Perry writes | Copy to |
|---|---|
| the `.so` file, renamed to `libentry.so` | `entry/libs/arm64-v8a/` |
| `ets/pages/Index.ets` | `entry/src/main/ets/pages/` |
| `cpp/types/libentry/Index.d.ts` | `entry/src/main/cpp/types/libentry/` |

## Widgets

| Works | How far |
|---|---|
| `Text`, `Button`, `VStack`, `HStack`, `Spacer`, `Divider`, `ScrollView`, `Section`, `ProgressView` | yes |
| `TextField`, `Toggle`, `Slider` | with `onChange` |
| `Image`, `ImageFile` | files from `assets/` |
| `VStack(items.map(…))` | rows from an array |
| `DatePicker`, `Calendar`, `TreeView` | yes |
| `Chart` | with the values that stand in the source |
| `Label`, `Link`, `Disclosure` | as a plain text or section |
| `Combobox` | shows only its first value |
| `Picker`, `WheelPicker`, `RadioGroup` | stay empty |
| `RichTextEditor` | without HTML and styles |

Any other widget, `LazyVStack` and `NavStack` too, does not work; most show a grey text that names it. In the [style object](../ui/styling.md) these work: colours, font, border,
round corners, padding, opacity and `hidden`.

## Limits

- Perry signs with a debug certificate. For Huawei's store, sign in DevEco Studio.
- It has been tried on the emulator, not on a real phone.
