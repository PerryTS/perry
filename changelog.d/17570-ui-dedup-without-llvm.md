- **perry/ui programs link on Windows without LLVM installed.** Dropping the
  runtime copy inside `perry_ui_windows.lib` needed `llvm-ar` and `llvm-nm`;
  without them perry skipped the step and MSVC's `link.exe` failed with
  LNK1227. Perry now reads the archives itself and writes the trimmed one with
  the `lib.exe` that comes with `link.exe` (#14960).
