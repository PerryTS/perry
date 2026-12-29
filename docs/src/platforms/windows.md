# Windows

Perry builds programs for Windows 10 and later, for x64 and ARM64 processors.

## What you need

One of these two linkers. Both make the same programs, and `perry doctor` shows which one Perry uses.

**LLVM, without Visual Studio** (recommended):

```powershell
winget install LLVM.LLVM
perry setup windows
```

`perry setup windows` downloads Microsoft's libraries, about 1.5 GB on disk, after you accept their license. In CI, pass
`--accept-license`.

**Visual Studio** (about 8 GB), with the workload *Desktop development with C++*, or only its build tools:

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools --override `
  "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

## Build

```powershell
perry compile app.ts -o app.exe
.\app.exe
```

A program that uses [`perry/ui`](../ui/overview.md) has the classic Windows controls and opens no console. To see its
`console.log`, add `--windows-subsystem console`.

## Good to know

- **Settings** (`preferencesSet`) are a file for each program in `%APPDATA%\Perry`.
- **The keychain** is a file for each program, encrypted for the signed-in user.
- Missing: camera, location, photo picker, scheduled notifications, `TabBar` and `SplitView`. Screen readers get
  [no extra information](../ui/widgets.md#screen-readers).

## WinUI 3 controls {#winui-3-fluent-target}

`--target windows-winui` uses the modern Fluent controls instead. The library for it does not come with Perry, so you
build it in a copy of Perry's source:

```powershell
cargo build --release -p perry-ui-windows-winui
cargo run --release -p perry -- compile docs/examples/ui/state/todo_app.ts `
  --target windows-winui -o todo-winui.exe
```

Fluent controls exist for `Text`, `Button`, `TextField`, `SecureField`, `Toggle`, `Slider`, `ProgressView`, `Section`,
`Spacer`, `Divider`, the stacks, `ScrollView` and `LazyVStack`. Other widgets do not appear beside them.

Each computer that runs the app needs the
[Windows App SDK runtime](https://learn.microsoft.com/windows/apps/windows-app-sdk/downloads), version 2.0.1 or later.
Ship the two files that Perry writes beside the program, `Microsoft.WindowsAppRuntime.Bootstrap.dll` and
`resources.pri`. Without the runtime the app starts with the classic controls; `PERRY_WINUI_DIAG=1` prints why.

## Windows 7 and 8 {#windows-7}

**Programs do not start on Windows 7.** They use system functions that it does not have. `--min-windows-version=7` or
`8` only writes an older version number into the program. Nobody tests Windows 8.

## If something fails

| Message | What to do |
|---|---|
| `LNK1181: cannot open input file 'user32.lib'` | Perry did not find the Windows SDK. Run `perry setup windows`, or install the SDK with Visual Studio |
| The controls look old | The Windows SDK lacks `mt.exe`. Install the SDK, or use LLVM |
| `os error 32` or `os error 5` while linking | The program is still running. Close it |
| "Windows protected your PC" for a downloaded `perry.exe` | Perry is not signed. Choose *More info*, then *Run anyway*, or install with `winget` |
