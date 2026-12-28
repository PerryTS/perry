# Summary

[Introduction](introduction.md)

---

# Getting Started

- [Installation](getting-started/installation.md)
- [Hello World](getting-started/hello-world.md)
- [First Native App](getting-started/first-app.md)
- [Project Configuration](getting-started/project-config.md)
- [Small-process memory profile](runtime/small-process-memory.md)
- [Automatic tiny programs](runtime/tiny-programs.md)

# Language

- [Supported Features](language/supported-features.md)
- [Iterator Helpers](language/iterator-helpers.md)
- [Type System](language/type-system.md)
- [Native Files](language/native-files.md)
- [C Libraries](language/c-libraries.md)
- [Native Layout Values](language/native-values.md)
- [Decorators](language/decorators.md)
- [Limitations](language/limitations.md)

# npm Packages

- [Porting Packages (experimental)](packages/porting.md)
- [Native Bindings — Overview](native-libraries/overview.md)
  - [Bundled Binding Governance](native-libraries/governance.md)
  - [Authoring a Native Binding](native-libraries/authoring-guide.md)
  - [`perry-ffi` ABI Reference](native-libraries/abi.md)
  - [Manifest Schema (spec v1)](native-libraries/manifest-v1.md)
  - [WebAssembly Components (`perry/component`)](native-libraries/components.md)
  - [Upstream Provenance Pins](native-libraries/upstream-pins.md)
  - [Zero-config Bindings and Faithfulness](native-libraries/zero-config-and-faithfulness.md)

# Multi-Threading

- [Overview](threading/overview.md)
- [parallelMap](threading/parallel-map.md)
- [parallelFilter](threading/parallel-filter.md)
- [spawn](threading/spawn.md)

# Native UI

- [Overview](ui/overview.md)
- [Cross-Platform Semantics](ui/semantics.md)
- [Widgets](ui/widgets.md)
- [Layout](ui/layout.md)
- [Styling](ui/styling.md)
  - [Styling Support Matrix](ui/styling-matrix.md)
- [State Management](ui/state.md)
  - [Web Runtime State and Listener Lifetime](ui/web-state.md)
  - [Web Runtime DOM Adapter](ui/web-dom.md)
- [Events](ui/events.md)
- [Canvas](ui/canvas.md)
- [Menus](ui/menus.md)
- [Tray Icon](ui/tray.md)
- [Dialogs](ui/dialogs.md)
- [Table](ui/table.md)
- [Animation](ui/animation.md)
- [Frame Callbacks](ui/on-frame.md)
- [Multi-Window](ui/multi-window.md)
- [Theming](ui/theming.md)
- [Camera](ui/camera.md)
- [WebView](ui/webview.md)

# Terminal UI

- [Overview](tui/overview.md)
- [Widgets](tui/widgets.md)
- [Hooks](tui/hooks.md)
- [Examples](tui/examples.md)

# Platforms

- [Overview](platforms/overview.md)
- [macOS](platforms/macos.md)
- [iOS](platforms/ios.md)
- [visionOS](platforms/visionos.md)
- [tvOS](platforms/tvos.md)
- [watchOS](platforms/watchos.md)
  - [Publishing to the App Store](platforms/watchos-app-store.md)
- [Android](platforms/android.md)
- [Wear OS](platforms/wearos.md)
- [HarmonyOS NEXT](platforms/harmonyos.md)
- [Windows](platforms/windows.md)
  - [Windows 7 Compatibility](platforms/windows-7.md)
- [Linux (GTK4)](platforms/linux.md)
- [Web](platforms/web.md)
- [WebAssembly](platforms/wasm.md)
- [WASI](platforms/wasi.md)
  - [Hosting a WASI 0.1 program](platforms/wasi-preview1-host.md)

# Standard Library

- [Overview](stdlib/overview.md)
- [File System](stdlib/fs.md)
- [HTTP & Networking](stdlib/http.md)
- [Databases](stdlib/database.md)
- [Cryptography](stdlib/crypto.md)
- [WebAssembly Modules (`node:wasi`)](stdlib/wasi.md)
- [Containers](stdlib/container.md)
- [Utilities](stdlib/utilities.md)
- [Other Modules](stdlib/other.md)
- [API Reference (auto-generated)](api/reference.md)

# Containers

- [Overview](container/overview.md)
- [Single-Container Lifecycle](container/containers.md)
- [Compose Orchestration](container/compose.md)
- [Networking](container/networking.md)
- [Volumes](container/volumes.md)
- [Security](container/security.md)
- [Production Patterns](container/production-patterns.md)
- [Determinism Across Backends](container/determinism.md)

# Internationalization

- [Overview](i18n/overview.md)
- [Interpolation & Plurals](i18n/interpolation.md)
- [Formatting](i18n/formatting.md)
- [CLI Tools](i18n/cli.md)

# Auto-Update

- [Overview](updater/overview.md)

# System APIs

- [Overview](system/overview.md)
- [Preferences](system/preferences.md)
- [Keychain](system/keychain.md)
- [Notifications](system/notifications.md)
- [Audio Capture](system/audio.md)
- [Audio Playback](system/audio_module.md)
- [Media Playback](system/media.md)
- [Geolocation & Image Picker](system/geolocation.md)
- [Background Tasks](system/background.md)
- [Other](system/other.md)

# Widgets

- [Widgets](widgets/overview.md)
  - [Creating Widgets](widgets/creating-widgets.md)
  - [Components & Modifiers](widgets/components.md)
  - [Configuration](widgets/configuration.md)
  - [Data Fetching](widgets/data-fetching.md)
  - [Cross-Platform Reference](widgets/platforms.md)
  - [watchOS Complications](widgets/watchos.md)
  - [Wear OS Tiles](widgets/wearos.md)

# Agent Tools

- [Agent Tools (`perry/tools`)](tools/overview.md)

# Plugins

- [Overview](plugins/overview.md)
- [Creating Plugins](plugins/creating-plugins.md)
- [Hooks & Events](plugins/hooks-and-events.md)
- [Native Extensions](plugins/native-extensions.md)
- [App Store Review](plugins/appstore-review.md)

# Testing

- [Test Structure](testing/test-structure.md)
- [Web-runtime Parity and Browser Smoke Tests](testing/web-runtime.md)
- [Test Registration (dark tests)](testing/test-registration.md)
- [Geisterhand (UI Fuzzer)](testing/geisterhand.md)
- [Node Compatibility Matrix](testing/node-compat-matrix.md)
- [node:http2 Conformance Fixtures](testing/http2-conformance.md)
- [CI Tiers (PR gate / sweep / full)](testing/ci-tiers.md)
- [Perry CLI Performance Reports (tak)](testing/tak-performance.md)
- [Claude Code Bundle Parity](testing/cc-parity.md)
- [CI Gate Scheduling](testing/ci-gate-scheduling.md)
- [Linux Incident Capture](testing/linux-incident-capture.md)

# CLI Reference

- [Commands](cli/commands.md)
- [Compiler Flags](cli/flags.md)
- [Environment Variables](cli/environment.md)
- [Watch Mode (`perry dev`)](cli/dev.md)
- [Build-time Values and Paths](cli/build-values.md)
- [Embedding Files (`--embed`)](cli/embedding.md)
- [Bun Programs (`--platform bun`)](cli/bun-platform.md)
- [Source-level Debugging](cli/debugging.md)
- [Cache Directory](cli/cache-dir.md)
- [Fast-math (`--fast-math`)](cli/fast-math.md)
- [Whole-program Analysis (`--facts`)](cli/whole-program-analysis.md)
- [Function Order (`--function-order`)](cli/function-order.md)
- [Native Host Programs](cli/native-hosts.md)
- [Compiler Diagnostics](cli/compiler-diagnostics.md)
- [Dynamic Stdlib Dispatch](cli/dynamic-dispatch.md)
- [No JavaScript Engine](cli/allow-js-runtime.md)
- [`PERRY_SANDBOX_BUILDRS`](cli/sandbox-buildrs.md)
- [`--emit-attest` (binary attestation sidecar)](cli/emit-attest.md)
- [`--emit-sandbox`](cli/emit-sandbox.md)
- [`--lockdown`](cli/lockdown.md)
- [Egress Allowlist (`allowedHosts`)](cli/allowed-hosts.md)
- [Per-Package Capabilities (`perry.permissions`)](cli/capabilities.md)
- [`perry audit --sbom`](cli/perry-audit-sbom.md)
- [Host Allowlist (nativeLibrary, compilePackages)](cli/allow-perry-features.md)
- [perry.toml Reference](cli/perry-toml.md)
- [Updates](cli/updates.md)
- [Update Checks in Your Apps](cli/app-updates.md)
- [Privacy & Telemetry](cli/telemetry.md)

---

# Internals

- [Memory Model](internals/memory-model.md)
- [Module evaluation](internals/module-evaluation.md)
- [JSON PropertyList reads](internals/json-property-list.md)
- [Retained function source](internals/retained-function-source.md)
- [RegExp program ownership and caching](internals/regexp-program-cache.md)
- [RegExp Unicode membership selection](internals/regex-unicode-selection.md)
- [WeakMap lookup and owned identity storage](internals/weakmap-owned-index-design.md)
  - [Implementation validation](internals/weakmap-owned-index-validation.md)
- [Mixed I32 field layouts](internals/layout-probe-i32.md)
- [Garbage Collector](internals/garbage-collector.md)
- [Explicit Memory Control](internals/explicit-memory.md)
- [The GC rooting invariant (codegen)](internals/gc-rooting-invariant.md)
  - [Runtime claim diagnostics](internals/runtime-claim-checks.md)
- [Program facts](internals/program-facts.md)
  - [Whole-program representation](internals/representation.md)
  - [Program facts dump](internals/program-facts-dump.md)
- [Native regions](internals/native-regions.md)
- [Native payloads](internals/native-payload.md)
- [Component host](internals/component-host.md)
- [Local binding type evidence](internals/local-binding-type-evidence.md)
- [Codegen mechanisms and workload evidence](internals/codegen-mechanisms.md)
- [Incremental GC step bounds](internals/gc-step-bounds.md)
- [RFC: rooting by construction](internals/rfc-rooting-by-construction.md)
- [Runtime throw provenance](internals/typed-throws.md)
- [Node-API host design](internals/node-api-host.md)
- [Generic fallback diagnostics](internals/fallback-diagnostics.md)

# Contributing

- [Architecture](contributing/architecture.md)
- [Crate policy](contributing/crate-policy.md)
- [Building from Source](contributing/building.md)
- [Environment Variables for Work on Perry](contributing/environment-variables.md)
- [Linux agent build storage](contributing/build-storage.md)
- [Translating the Docs](contributing/translating.md)
- [Landing Pull Requests](contributing/merging.md)
- [Releasing Perry](contributing/releasing.md)
