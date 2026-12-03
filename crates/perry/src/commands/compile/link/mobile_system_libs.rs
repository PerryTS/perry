//! System dependencies shared by executable and static archive host links.

use super::CompilationContext;
use std::process::Command;

pub(super) fn ios(cmd: &mut Command, ctx: &CompilationContext) {
    // iOS frameworks
    cmd.arg("-framework")
        .arg("UIKit")
        .arg("-framework")
        .arg("Foundation")
        .arg("-framework")
        .arg("WebKit") // perry/ui WebView (#658) — WKWebView.
        .arg("-framework")
        .arg("CoreGraphics")
        .arg("-framework")
        .arg("Security")
        .arg("-framework")
        .arg("CoreFoundation")
        .arg("-framework")
        .arg("SystemConfiguration")
        .arg("-framework")
        .arg("QuartzCore")
        .arg("-framework")
        .arg("AVFAudio") // AVAudioEngine for audio capture
        .arg("-framework")
        .arg("AVFoundation") // Camera capture (AVCaptureSession)
        .arg("-framework")
        .arg("CoreMedia") // CMSampleBuffer
        .arg("-framework")
        .arg("CoreVideo") // CVPixelBuffer
        .arg("-framework")
        .arg("UserNotifications") // UNUserNotificationCenter (perry/system notificationSend)
        .arg("-framework")
        .arg("CoreLocation") // CLCircularRegion for UNLocationNotificationTrigger (#96)
        .arg("-framework")
        .arg("MediaPlayer") // perry/media — Now Playing + Remote Command Center
        .arg("-framework")
        .arg("MapKit") // perry/ui MapView (#517) — MKMapView
        .arg("-framework")
        .arg("PDFKit") // perry/ui PdfView (#516) — PDFView
        .arg("-framework")
        .arg("BackgroundTasks") // perry/background BGTaskScheduler (#538)
        .arg("-framework")
        .arg("Network") // perry/system network reachability (#582)
        .arg("-liconv")
        .arg("-lresolv")
        .arg("-lobjc")
        .arg("-lSystem");
    if ctx.native_module_imports.contains("perry/ios") {
        // FoundationModels is Swift-only. The bridge object is compiled
        // in platform_cmd; weak-link so the app's iOS 17 deployment
        // target still launches and reports `unsupported` before iOS 26.
        cmd.arg("-weak_framework").arg("FoundationModels");
    }
}

pub(super) fn visionos(cmd: &mut Command) {
    cmd.arg("-framework")
        .arg("SwiftUI")
        .arg("-framework")
        .arg("UIKit")
        .arg("-framework")
        .arg("Foundation")
        .arg("-framework")
        .arg("CoreGraphics")
        .arg("-framework")
        .arg("Security")
        .arg("-framework")
        .arg("CoreFoundation")
        .arg("-framework")
        .arg("SystemConfiguration")
        .arg("-framework")
        .arg("QuartzCore")
        .arg("-framework")
        .arg("AVFAudio")
        .arg("-framework")
        .arg("AVFoundation")
        .arg("-framework")
        .arg("CoreMedia")
        .arg("-framework")
        .arg("CoreVideo")
        .arg("-framework")
        .arg("MediaPlayer") // perry/media — Now Playing + Remote Command Center
        .arg("-framework")
        .arg("MapKit") // perry/ui MapView (#517) — MKMapView (visionOS)
        .arg("-framework")
        .arg("PDFKit") // perry/ui PdfView (#516) — PDFView (visionOS)
        .arg("-framework")
        .arg("BackgroundTasks") // perry/background BGTaskScheduler (#538)
        .arg("-liconv")
        .arg("-lresolv")
        .arg("-lobjc")
        .arg("-lSystem");
}

pub(super) fn tvos(cmd: &mut Command) {
    // tvOS frameworks (UIKit-based, like iOS)
    cmd.arg("-framework")
        .arg("UIKit")
        .arg("-framework")
        .arg("Foundation")
        .arg("-framework")
        .arg("CoreGraphics")
        .arg("-framework")
        .arg("Security")
        .arg("-framework")
        .arg("CoreFoundation")
        .arg("-framework")
        .arg("SystemConfiguration")
        .arg("-framework")
        .arg("QuartzCore")
        .arg("-framework")
        .arg("AVFoundation")
        .arg("-framework")
        .arg("GameController")
        .arg("-framework")
        .arg("Metal")
        .arg("-framework")
        .arg("MapKit") // perry/ui MapView (#517) — MKMapView (tvOS)
        .arg("-framework")
        .arg("MediaPlayer") // perry/media — Now Playing + Siri Remote
        .arg("-framework")
        .arg("BackgroundTasks") // perry/background BGTaskScheduler (#538)
        .arg("-liconv")
        .arg("-lresolv")
        .arg("-lobjc")
        .arg("-lSystem");
}

pub(super) fn harmonyos(cmd: &mut Command) {
    // OpenHarmony system libraries. musl folds m/pthread/dl into libc.a so
    // the -l flags are no-ops on the toolchain side; we emit them anyway
    // because cargo's static archives reference them and the OHOS dynamic
    // linker resolves them at load time.
    cmd.arg("-Wl,--allow-multiple-definition")
        .arg("-lm")
        .arg("-lpthread")
        .arg("-ldl");
    // `libace_napi.z.so` provides napi_module_register + napi_create_*
    // (consumed by perry-runtime/src/ohos_napi.rs). OHOS naming convention
    // is `<name>.z.so` — the `-l` flag strips `lib` and `.so` but NOT the
    // middle `.z`, so `-lace_napi.z` is the deliberate spelling.
    cmd.arg("-lace_napi.z");
    // `libhilog_ndk.z.so` provides OH_LOG_Print, used by Perry's
    // `js_console_log_*` family on harmonyos to route compiled-TS
    // console output to hilog (so Perry-emitted log lines surface
    // in DevEco/hdc the same way ArkTS console.log does), and by the
    // arkts_callbacks bridge for diagnostic register/invoke traces.
    cmd.arg("-lhilog_ndk.z");
    // `libtime_service_ndk.so` provides OH_TimeService_GetTimeZone,
    // referenced by the `iana-time-zone` crate (pulled in transitively
    // by `chrono` etc.) when it detects an OHOS target. The OHOS
    // dynamic loader rejects libentry.so at app launch if this isn't
    // listed in DT_NEEDED. Note: no `.z.` in the soname, unlike the
    // ace_napi / hilog_ndk libs above.
    cmd.arg("-ltime_service_ndk");
}

pub(super) fn android(cmd: &mut Command) {
    // Android system libraries
    // libandroid provides ANativeWindow_fromSurface etc. used by perry-ui-android
    // (camera / surface paths). Without -landroid the .so links clean but
    // dlopen fails at runtime: cannot locate symbol "ANativeWindow_fromSurface".
    cmd.arg("-Wl,--allow-multiple-definition")
        .arg("-lm")
        .arg("-ldl")
        .arg("-llog")
        .arg("-landroid");
}
