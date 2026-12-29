# Environment variables

These variables change how Perry compiles a program, how a compiled program runs, and
how `perry publish` signs one. Where a flag or a key in a file does the same, the last
column names it. Use that one: it stands in the project or in the command, and the
variable stays in the terminal. A flag wins over its variable, and the variable wins
over `perry.toml` and `package.json`.

A variable marked "deprecated" still works in this version, with a warning. The next
version ignores it. `perry run` and `perry dev` do not have these options.

In the column of values, `1` alone means that the variable is off and `1` turns it on.
`0` alone means that it is on and `0` turns it off. The default stands in parentheses.

The variables for work on Perry itself have
[their own page](../contributing/environment-variables.md). They may change or go in any
release.

## Compile: what the program may do

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_ALLOW_EVAL` | `1` | Compiles a program that contains `eval`, `new Function` or an `import()` whose module is known only at run time, although `perry.eval = "error"` or `perry.strict` in package.json, or `--strict-dynamic-import`, would stop it; for one build. | `perry.eval` in package.json |
| `PERRY_ALLOW_UNIMPLEMENTED` | `1` | Compiles calls of Node APIs that Perry lacks as errors at run time, although `--strict-unimplemented` would stop the build. | `perry.strict` in package.json |
| `PERRY_ALLOW_DYNAMIC_STDLIB` | `1` allows, `0` refuses | Decides whether the program may call a standard-library function by a name computed at run time. | `perry.allowDynamicStdlibDispatch` in package.json |
| `PERRY_ALLOW_PERRY_FEATURES` | `1` allows, `0` refuses | Puts every package on, or takes every package off, the lists of packages that may ship native code or be compiled. | `perry.allow` in package.json |
| `PERRY_ALLOW_COMPUTED_PROTO_WRITES` | `1` | Lets a write under a key known only at run time change an object's prototype through `__proto__`. | deprecated, use `--allow-computed-proto-writes` |
| `PERRY_ALLOW_COMPUTED_BUILTIN_WRITES` | `1` | Lets a write under a key known only at run time replace a built-in function that the program calls. | deprecated, use `--allow-computed-builtin-writes` |
| `PERRY_EVAL_CSP` | `0` (on) | `0` makes the empty probe `new Function("")` succeed as in Node; by default it reports that code generation is not available. |  |
| `PERRY_GLOBAL_SCRIPT_THIS` | `1` | Compiles CommonJS modules so that their top-level `this` is `globalThis` and not `module.exports`. |  |
| `PERRY_BS3_OWNER` | `1` | Uses Perry's own implementation of the `better-sqlite3` package. |  |
| `PERRY_LOCKDOWN` | `1` on, `0` off | Stops the build when a check finds a call that starts programs, or native libraries. | `--lockdown`, `perry.lockdown` in package.json |
| `PERRY_EMIT_ATTEST` | `1` on, `0` off | Writes a file with the hashes of the binary and its inputs next to it. | deprecated, use `--emit-attest`, `perry.emitAttest` in package.json |
| `PERRY_EMIT_SANDBOX` | `1` on, `0` off | Writes a sandbox profile for the binary next to it. | deprecated, use `--emit-sandbox`, `perry.emitSandbox` in package.json |
| `PERRY_SANDBOX_BUILDRS` | `1` | Runs the `build.rs` scripts of native libraries in a sandbox. |  |
| `PERRY_REQUIRE_FAITHFUL_BINDINGS` | `1` | Stops the build when a native binding does not cover the API of the package it replaces. |  |
| `PERRY_LOCK_FROZEN` | `1` | Stops the build when `perry.lock` would have to change. |  |
| `PERRY_LOCK_UPDATE` | package names, separated by commas | Accepts new hashes in `perry.lock` for the packages named. |  |

## Compile: code and size

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_DEBUG_BUILD` | `1` on, `0` off | Compiles as fast as possible and leaves the program slow. | `--debug`, `[build] debug` in perry.toml |
| `PERRY_LL_OPT_LEVEL` | `0`, `1`, `2`, `3`, `s`, `z` (`s`) | Sets how hard LLVM optimizes the program's code; `0` is what `--debug` uses. | `--debug` for `0` |
| `PERRY_TARGET_CPU` | CPU name (the target's fixed baseline) | Sets the oldest processor the program must run on. | `--march`, `[build] march` in perry.toml |
| `PERRY_FAST_MATH` | `1` | Lets LLVM reorder floating-point sums, which can change the last digits of a result. | deprecated, use `--fast-math`, `perry.fastMath` in package.json |
| `PERRY_FP_CONTRACT` | `off`, `on`, `fast` (`off`) | Lets a multiplication and an addition become one instruction, which can change the last digit. | deprecated, use `--fp-contract` |
| `PERRY_FUNCTION_SOURCE` | `full`, `header` (`full`) | Sets how much source text the binary keeps for `Function.prototype.toString`. | deprecated, use `--function-source` |
| `PERRY_TREE_SHAKE` | `1` | Leaves out modules of `node_modules` that the program cannot reach. | `perry.experiments.treeShake` in package.json |
| `PERRY_DEBUG_SYMBOLS` | `1` | Keeps debug information in the binary for a debugger or a profiler. | deprecated, use `--debug-symbols` |
| `PERRY_KEEP_SYMBOLS` | `1` | Keeps the function names in the binary, without line information. |  |
| `PERRY_SOURCE_ROOT` | directory | Stores the source paths in the binary relative to this directory. | deprecated, use `--source-root` |
| `PERRY_SOURCE_ROOT_TARGET` | absolute path (`/`) | Sets the path that stands in the binary for the source root. | deprecated, use `--source-root-target` |
| `PERRY_OPT_REPORT` | `1` or `text`, `json` (off) | Reports the values whose type Perry could not prove, and why. | deprecated, use `--opt-report` |
| `PERRY_SKIP_CODEGEN` | `1` | Skips the `perry.codegen` steps of package.json. | deprecated, use `--no-codegen` |

## Compile: whole-program analysis, memory and progress

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_PROGRAM_FACTS` | `0` | `0` skips the whole-program analysis; the program is slower and means the same. | deprecated, use `--facts off` |
| `PERRY_FACTS_MODE` | `production`, `dev`, `off` (`production`) | Selects how the whole-program analysis is used. | `--facts` |
| `PERRY_FACTS_MAX_WORK` | work units, `0` for no limit (no limit) | Stops the whole-program analysis after this much work. | `--facts-budget` |
| `PERRY_FACTS_MAX_MEMORY` | gigabytes, `0` for no limit (half of the free memory) | Stops the whole-program analysis when the compiler holds this much memory. | `--facts-memory` |
| `PERRY_FACTS_BUDGET_SECS` | seconds, `0` for no limit (1800) | Stops the whole-program analysis after this time. | — |
| `PERRY_FACTS_STOP_AT_UNKNOWN` | number | Stops at the n-th value that the analysis cannot know and explains it. | deprecated, use `--facts dev --facts-stop-at` |
| `PERRY_FACTS_UNKNOWN_SEEDS` | `1` | Lists every value that the analysis cannot know. | deprecated, use `--facts dev --facts-list-unknown` |
| `PERRY_CODEGEN_MEMORY_MB` | megabytes (a share of the free memory) | Sets the memory that the compiler tries to stay within. |  |
| `PERRY_CODEGEN_CPU_SLOTS` | number (the physical cores) | Sets how many processor cores code generation uses. |  |
| `PERRY_CODEGEN_PROGRESS` | `1` | Prints one line per phase of code generation, also outside a terminal. | `perry -v` |
| `PERRY_HUGE_PAGES` | `on`, `off` (off in a debug build only) | Decides whether the compiler uses large memory pages on Linux. |  |

## Compile: caches

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_CACHE_DIR` | directory (`<project>/node_modules/.cache/perry`) | Sets where Perry keeps its caches for a project. | `--cache-dir`, `[perry] cacheDir` in perry.toml |
| `PERRY_NO_CACHE` | `1` | Compiles every module again and reads no cache. | `--no-cache` |
| `PERRY_LIB_CACHE_DIR` | directory (the user's cache folder) | Sets where Perry unpacks its compressed runtime libraries. |  |
| `PERRY_UNIT_CACHE_MAX_MB` | megabytes | Limits the size of the store of compiled LLVM units and analysis results. |  |

## Compile: tools and files Perry looks for

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_LLVM_CLANG` | path | The `clang` to use for the steps that need one. |  |
| `PERRY_LLVM_OPT` | path | The LLVM `opt` to use when code generation does not run inside Perry. |  |
| `PERRY_LLVM_AR` | path | The `llvm-ar` that writes and reads archives. |  |
| `PERRY_LLVM_NM` | path | The `llvm-nm` that lists the symbols of an archive. |  |
| `PERRY_LLVM_OBJCOPY` | path | The `llvm-objcopy` that prepares an archive. |  |
| `PERRY_LLVM_LIB` | path | The `llvm-lib` that writes archives for Windows. |  |
| `PERRY_LLD_LINK` | path | The `lld-link` that links programs for Windows. |  |
| `PERRY_LD64.LLD` | path | The `ld64.lld` that links programs for Apple systems on Linux; a shell cannot export a name with a dot, so set it with `env`. |  |
| `PERRY_LD` | path | The linker that joins the objects of one module. |  |
| `PERRY_NO_CLANG_PROBE` | `1` | Skips the check, and the hint, about a `clang` that may not fit. |  |
| `PERRY_XCRUN` | path | The `xcrun` that compiles Metal shaders. |  |
| `PERRY_GLSLC` | path | The `glslc` that compiles Vulkan shaders. |  |
| `PERRY_DXC` | path | The `dxc` that compiles Direct3D 12 shaders. |  |
| `PERRY_SFW` | path (the `sfw` on `PATH`) | The Socket Firewall program that `perry install` runs through. |  |
| `PERRY_RUNTIME_DIR` | directory | Looks here first for the runtime libraries. |  |
| `PERRY_LIB_DIR` | directory | Looks here for the runtime libraries, after `PERRY_RUNTIME_DIR`. |  |
| `PERRY_WORKSPACE_ROOT` | directory | The Perry source tree from which the runtime is built for a program. |  |
| `PERRY_NO_AUTO_FETCH` | `1` | Downloads no missing part of Perry during a build and reports it instead. |  |
| `PERRY_RELEASE_MIRROR` | URL or directory (GitHub) | Downloads the parts of Perry from here and not from GitHub; the signature is checked in the same way. |  |

## `perry dev`

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_DEV_VERBOSE` | `1` | Shows how much each build reused. |  |
| `PERRY_DEV_VERIFY` | `1` | Compares every build with a full one, and fails if they differ. |  |
| `PERRY_DEV_SESSION_MB` | megabytes (a quarter of the computer's memory) | Limits the memory that the kept modules may take; above it, Perry drops them and reads all again. |  |
| `PERRY_DEV_SESSION` | `0` | Keeps unchanged modules in memory between two builds of `perry dev`. |  |

## Compile: another system than this one

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_IOS_SYSROOT` | directory (`/opt/apple-sysroot/ios`) | The iOS SDK for a build on Linux. |  |
| `PERRY_IOS_SIMULATOR_SYSROOT` | directory (`/opt/apple-sysroot/ios-simulator`) | The SDK of the iOS simulator for a build on Linux. |  |
| `PERRY_MACOS_SYSROOT` | directory (`/opt/apple-sysroot/macos`) | The macOS SDK for a build on Linux. |  |
| `PERRY_TVOS_SYSROOT` | directory (`/opt/apple-sysroot/tvos`) | The tvOS SDK for a build on Linux. |  |
| `PERRY_TVOS_SIMULATOR_SYSROOT` | directory (`/opt/apple-sysroot/tvos-simulator`) | The SDK of the tvOS simulator for a build on Linux. |  |
| `PERRY_WINDOWS_SYSROOT` | directory (the SDK that `perry setup windows` installs) | The Windows SDK for a build on another system, or on Windows without Visual Studio. |  |
| `PERRY_LINUX_SYSROOT` | directory | The files of an x86-64 Linux with glibc for a build on another system. |  |
| `PERRY_LINUX_ARM64_SYSROOT` | directory | The files of an ARM64 Linux with glibc for a build on another system. |  |
| `PERRY_LINUX_ARM64_CC` | program (`aarch64-linux-gnu-gcc`) | The C compiler that links for ARM64 Linux with glibc. |  |
| `PERRY_LINUX_MUSL_SYSROOT` | directory | The files of a Linux with musl for a build on another system. |  |
| `PERRY_LINUX_MUSL_CC` | program (`musl-gcc`) | The C compiler that links for x86-64 Linux with musl. |  |
| `PERRY_LINUX_MUSL_AARCH64_CC` | program (`aarch64-linux-musl-gcc`) | The C compiler that links for ARM64 Linux with musl. |  |
| `PERRY_WATCHOS_ARM64_32` | `1` | Builds for watches with 32-bit addresses as well. |  |
| `PERRY_WATCHOS_MIN` | version | The oldest watchOS version that the app supports. |  |
| `PERRY_DT_PLATFORM_VERSION` | version (from the SDK) | The SDK version written into an Apple app's `Info.plist`. |  |
| `PERRY_DT_SDK_BUILD` | build number | The SDK build written into an Apple app's `Info.plist`. |  |
| `PERRY_DT_PLATFORM_BUILD` | build number (the SDK build) | The platform build written into an Apple app's `Info.plist`. |  |
| `PERRY_DT_XCODE` | number | The Xcode version written into an Apple app's `Info.plist`. |  |
| `PERRY_DT_XCODE_BUILD` | build number | The Xcode build written into an Apple app's `Info.plist`. |  |

## Run: every compiled program

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_GC_HEAP_LIMIT` | megabytes (from the system or the container) | The heap size that the collector tries to stay within. |  |
| `PERRY_GC_LOG` | `1` | Prints one line per garbage collection; set it also when you compile. |  |
| `PERRY_THREAD_STACK_SIZE` | bytes, at least 1048576 (33554432) | The stack size of the threads that a program starts. |  |
| `PERRY_FORK_EXECPATH` | path | The program that `child_process.fork` starts, when the call names none. | `execPath` in the call |
| `PERRY_FS_WATCH_POLL` | `1` | Makes `fs.watch` look for changes in intervals, for file systems that report none. |  |
| `PERRY_EXPERIMENTAL_VM_MODULES` | `1` | Turns on `vm.SourceTextModule`, like Node's `--experimental-vm-modules`. |  |
| `PERRY_FUNCTION_ORDER_OUT` | file | Where a binary built with `--record-function-order` writes the order of its functions. |  |
| `PERRY_NO_UPDATE_CHECK` | `1` | Turns off the update check of Perry, and of programs that have one. | `[update]` in the config file |
| `PERRY_STUB_DIAG` | `off`, `verbose` (one line per function) | Sets how a program reports that it called a Node function that does nothing yet. |  |
| `PERRY_STRICT_STUBS` | `1` | Throws an error when the program calls a Node function that does nothing yet. |  |
| `PERRY_I18N_DEBUG` | `1` | Writes how the app chose its language to `~/Documents/i18n-debug.log`. |  |
| `PERRY_TUI_HEADLESS` | `<columns>x<rows>` | Runs a `perry/tui` program without a terminal, at this size. |  |
| `PERRY_TUI_INPUT` | keys | The keys that such a `perry/tui` program receives. |  |

## Run: WebAssembly

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_LISTEN_FDS` | descriptors, separated by commas | The open sockets that a WASI host hands to the program's servers. |  |
| `PERRY_LISTEN_ADDRS` | addresses, separated by commas | The addresses of those sockets, in the same order. |  |
| `PERRY_SIGNAL_FD` | descriptor | The descriptor on which a WASI host reports signals. |  |
| `PERRY_WEB_PREOPEN` | directories, separated by `:` | The directories that a web build may read and write when it runs in Node. |  |
| `PERRY_WASM_NET` | `1` | Links network support into a WASI program. |  |
| `PERRY_WASM_DISCARD` | `1` | Links support for handing memory back to a WASI host. |  |

## Run: apps and windows

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_APP_ID` | name | The name under which the updater of a desktop app keeps its files. |  |
| `PERRY_APP_GROUP` | name (`group.perryapp`) | The Apple app group that an app shares with its widgets. |  |
| `PERRY_MAP_SERVICE_TOKEN` | token | The key for the map widget on Windows. |  |
| `PERRY_BING_MAPS_KEY` | token | The older name of `PERRY_MAP_SERVICE_TOKEN`, still read when that one is not set. | `PERRY_MAP_SERVICE_TOKEN` |

## Run: containers

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_CONTAINER_BACKEND` | names, separated by commas | The container programs to try, in this order, such as `podman,docker`. | `setBackends()` |
| `PERRY_CONTAINER_OP_TIMEOUT_SECS` | seconds (300) | How long one container command may take. |  |
| `PERRY_CONTAINER_VERIFY_IMAGES` | `1`, `0` (`0`) | `1` refuses every image whose signature `cosign` does not confirm. |  |
| `PERRY_ALLOW_UNTRUSTED_SHARED_KERNEL` | `1` | Lets a workload marked as untrusted run in a container that shares the kernel of the host. |  |
| `PERRY_NO_INSTALL_PROMPT` | `1` | Does not offer to install a container program when none is found. |  |
| `PERRY_NO_DEFAULT_SIGINT_CLEANUP` | `1` | Leaves the containers running when the user stops the program with Ctrl+C. |  |

## Publish and sign

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_LICENSE_KEY` | key | The Perry Hub license for `perry publish`. | `--license-key` |
| `PERRY_APPLE_TEAM_ID` | id | The Apple developer team. | `--apple-team-id` |
| `PERRY_APPLE_IDENTITY` | name | The signing identity of the Apple certificate. | `--apple-identity` |
| `PERRY_APPLE_CERTIFICATE` | any value | Tells `perry publish` that Apple signing is set up, so that it does not start the setup; it does not read a certificate from it. | `--certificate` |
| `PERRY_APPLE_CERTIFICATE_PASSWORD` | password | The password of the Apple certificate. |  |
| `PERRY_APPLE_NOTARIZE_CERTIFICATE_PASSWORD` | password | The password of the certificate for notarization. |  |
| `PERRY_APPLE_INSTALLER_CERTIFICATE_PASSWORD` | password | The password of the certificate for installers. |  |
| `PERRY_APPLE_P8_KEY` | path | The App Store Connect key file. | `--apple-p8-key` |
| `PERRY_APPLE_KEY_ID` | id | The id of that key. | `--apple-key-id` |
| `PERRY_APPLE_ISSUER_ID` | id | The issuer id of that key. | `--apple-issuer-id` |
| `PERRY_PROVISIONING_PROFILE` | path | The provisioning profile of the app. | `--provisioning-profile` |
| `PERRY_ANDROID_KEYSTORE` | path | The keystore that signs an Android app. | `--android-keystore` |
| `PERRY_ANDROID_KEYSTORE_PASSWORD` | password | The password of the keystore. | `--android-keystore-password` |
| `PERRY_ANDROID_KEY_ALIAS` | name | The key in the keystore. | `--android-key-alias` |
| `PERRY_ANDROID_KEY_PASSWORD` | password | The password of that key. | `--android-key-password` |
| `PERRY_GOOGLE_PLAY_KEY_PATH` | path | The Google Play service account file. | `--google-play-key` |
| `PERRY_HARMONYOS_BUNDLE_NAME` | name | The bundle name of a HarmonyOS app. |  |
| `PERRY_HARMONYOS_P12` | path | The keystore that signs a HarmonyOS app. | `--p12-keystore` |
| `PERRY_HARMONYOS_P12_PASSWORD` | password | The password of that keystore; better than the flag, which other users of the computer can see. | `--p12-password` |
| `PERRY_HARMONYOS_KEY_ALIAS` | name (`debugKey`) | The key in that keystore. | `--harmonyos-key-alias` |
| `PERRY_HARMONYOS_KEY_PASSWORD` | password (that of the keystore) | The password of that key. |  |
| `PERRY_HARMONYOS_CERT` | path | The certificate chain of a HarmonyOS app. | `--harmonyos-cert` |
| `PERRY_HARMONYOS_PROFILE` | path | The signed profile of a HarmonyOS app. | `--harmonyos-profile` |
| `PERRY_HARMONYOS_SIGN_ALG` | name (`SHA256withECDSA`) | The signature algorithm of a HarmonyOS app. |  |
| `PERRY_HARMONYOS_HAPSIGN` | path | The `hap-sign-tool.jar` that signs the app. |  |

## Perry itself

| Variable | Values | What it does | The same as |
|---|---|---|---|
| `PERRY_NO_TELEMETRY` | `1` | Sends no usage data. |  |
| `PERRY_UPDATE_MODE` | `off`, `notify`, `prompt`, `auto` | Sets for one run what Perry does about a new version. | `[update]` in the config file |
| `PERRY_UPDATE_SERVER` | URL | Looks for updates of Perry here first. | `[update] server` in the config file |
| `PERRY_MAIN_STACK_MB` | megabytes | The stack size of the compiler, for source files that nest very deeply. |  |
