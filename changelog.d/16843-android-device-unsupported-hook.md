- **Android: a device check from native libraries.** A native library linked
  into the app can export `perry_device_unsupported_reason(files_dir, build)`.
  `PerryActivity` asks it after loading `libperry_app.so` and before
  `nativeInit`. If it returns a reason, the activity shows "<App> can't run on
  this device", the reason and a Close button, and never runs the app. Without
  the symbol, nothing changes. The symbol is looked up in the app library's
  own image, because `System.loadLibrary` loads it local.
