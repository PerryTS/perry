package com.perry.app

import android.app.Activity
import android.content.ComponentCallbacks2
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.widget.FrameLayout
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

/**
 * Minimal Activity that hosts a Perry-compiled native UI.
 *
 * Lifecycle:
 * 1. onCreate: create root FrameLayout, request runtime permissions
 * 2. After permissions granted: init PerryBridge, load native lib, spawn native thread
 * 3. Native thread runs the compiled TypeScript (which creates widgets via JNI)
 * 4. Native thread calls App() which blocks forever
 * 5. onDestroy: signal native thread to unpark and exit
 */
class PerryActivity : Activity() {

    private lateinit var rootLayout: FrameLayout
    private var nativeStarted = false

    companion object {
        private const val PERMISSION_REQUEST_CODE = 100
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        // Switch from splash theme to normal theme before inflating layout
        setTheme(android.R.style.Theme_Material_Light_NoActionBar)

        // Keep content below the status / nav bars. Two layout regimes are in
        // play and the host padding has to follow whichever one is live:
        //   * API < 35 — the decor view fits system windows (explicitly on
        //     30-34, by default below that), so the content view is already
        //     inset and any padding we add here is just blank space.
        //   * API >= 35 — we target SDK 35, so Android 15 forces edge-to-edge
        //     and setDecorFitsSystemWindows() is a no-op. Nothing insets the
        //     content; without padding the UI draws under the system bars.
        // So pad from the insets we are actually handed rather than branching
        // on SDK_INT: the decor consumes them in the first regime (leaving us
        // to pad by zero) and passes them through in the second. This also
        // covers the nav bar, display cutouts and landscape, which a top-only
        // status_bar_height pad does not. getSafeAreaInsets() is no help here
        // — it still returns zeros on Android.
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            @Suppress("DEPRECATION")
            window.setDecorFitsSystemWindows(true)
        }
        window.clearFlags(android.view.WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS)
        // System bars follow the light/dark appearance (as iOS's status bar
        // does): white with dark icons, or black with light icons.
        val night = (resources.configuration.uiMode and
            android.content.res.Configuration.UI_MODE_NIGHT_MASK) ==
            android.content.res.Configuration.UI_MODE_NIGHT_YES
        val barColor = if (night) android.graphics.Color.BLACK else android.graphics.Color.WHITE
        window.statusBarColor = barColor
        window.navigationBarColor = barColor
        if (!night && android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.M) {
            var flags = android.view.View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
            if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) {
                flags = flags or android.view.View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
            }
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = flags
        }

        rootLayout = FrameLayout(this)
        ViewCompat.setOnApplyWindowInsetsListener(rootLayout) { view, windowInsets ->
            val bars = windowInsets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
            )
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            WindowInsetsCompat.CONSUMED
        }
        setContentView(rootLayout)

        // Store device locale in SharedPreferences so preferencesGet("AppleLanguages") works
        // cross-platform (matches iOS NSUserDefaults key)
        val locale = java.util.Locale.getDefault().language
        getSharedPreferences("perry_prefs", 0).edit()
            .putString("AppleLanguages", locale)
            .apply()

        // Initialize the bridge with this Activity
        PerryBridge.init(this, rootLayout)

        // #1138 — install optional `@perryts/google-auth` Kotlin
        // bridge if the package is present in the produced APK.
        // Uses reflection so the call is a no-op when the package
        // isn't installed (keeps the template build green for apps
        // that don't depend on Google Sign In).
        try {
            val cls = Class.forName("com.perryts.googleauth.PerryGoogleAuth")
            cls.getMethod("install", android.content.Context::class.java)
               .invoke(null, this)
        } catch (_: ClassNotFoundException) {
            // not installed — fine
        } catch (e: Throwable) {
            android.util.Log.w("PerryActivity",
                "PerryGoogleAuth.install failed: ${e.message}")
        }

        // Issue #583: capture the cold-start URL (if any). Tapping a
        // `myapp://…` link or a Universal-Link `https://yourdomain.com/…`
        // launches us with `intent.data` populated. The bridge holds the
        // URL until the JS module's `appOnOpenUrl` registers its handler.
        intent?.data?.toString()?.let { PerryBridge.onDeepLinkColdStart(it) }

        // Notification tap (#97): a banner tap launches us with the
        // notification id as an Intent extra. On a cold start the native
        // library isn't loaded yet, so the bridge logs and skips (no JS
        // callback can be registered before the app has run).
        PerryBridge.handleNotificationTapIntent(intent)

        // Request any dangerous runtime permissions declared in the manifest
        // before starting native code, so they're available when needed.
        val needed = getDangerousPermissionsToRequest()
        if (needed.isNotEmpty()) {
            requestPermissions(needed.toTypedArray(), PERMISSION_REQUEST_CODE)
        } else {
            startNative()
        }
    }

    /**
     * Find all dangerous permissions declared in the manifest that haven't been granted yet.
     * This covers RECORD_AUDIO, ACCESS_FINE_LOCATION, CAMERA, etc. — whatever the app declares.
     */
    private fun getDangerousPermissionsToRequest(): List<String> {
        return try {
            val info = packageManager.getPackageInfo(packageName, PackageManager.GET_PERMISSIONS)
            val requested = info.requestedPermissions ?: return emptyList()
            requested.filter { perm ->
                ContextCompat.checkSelfPermission(this, perm) != PackageManager.PERMISSION_GRANTED
            }
        } catch (e: Exception) {
            emptyList()
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)

        when (requestCode) {
            PERMISSION_REQUEST_CODE -> {
                // Start native regardless of whether permissions were granted or denied.
                // The app code will handle missing permissions gracefully.
                startNative()
            }
            43 -> { // LOCATION_PERMISSION_REQUEST (legacy)
                val granted = grantResults.isNotEmpty() &&
                    grantResults[0] == PackageManager.PERMISSION_GRANTED
                PerryBridge.onLocationPermissionResult(granted)
            }
            44 -> { // AUDIO_PERMISSION_REQUEST (legacy)
                val granted = grantResults.isNotEmpty() &&
                    grantResults[0] == PackageManager.PERMISSION_GRANTED
                PerryBridge.onAudioPermissionResult(granted)
            }
            45 -> { // GEOLOCATION_PERMISSION_REQUEST (issue #552)
                val granted = grantResults.isNotEmpty() &&
                    grantResults.any { it == PackageManager.PERMISSION_GRANTED }
                PerryBridge.onGeolocationPermissionResult(granted)
            }
        }
    }

    /**
     * Issue #583: foreground deep-link delivery. The OS calls this when the
     * Activity is already running (singleTop launchMode in the manifest)
     * and the user taps a deep link — the new URL arrives in this Intent
     * rather than via a fresh onCreate.
     */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        intent.data?.toString()?.let { PerryBridge.onDeepLinkForeground(it) }
        // Notification tap while the app is alive (#97): the tap
        // PendingIntent uses FLAG_ACTIVITY_SINGLE_TOP, so it lands here
        // rather than in a fresh onCreate.
        PerryBridge.handleNotificationTapIntent(intent)
    }

    @Deprecated("Required to wire pre-existing file dialog and the issue #552 image picker")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        when (requestCode) {
            42 -> PerryBridge.onFileDialogResult(resultCode, data) // FILE_PICK_REQUEST
            46 -> PerryBridge.onImagePickerResult(resultCode, data) // IMAGE_PICK_REQUEST (#552)
        }
    }

    /** The app's version code, handed to the device check (a new version may check again). */
    private fun versionCode(): String = try {
        val info = packageManager.getPackageInfo(packageName, 0)
        if (android.os.Build.VERSION.SDK_INT >= 28) {
            info.longVersionCode.toString()
        } else {
            @Suppress("DEPRECATION")
            info.versionCode.toString()
        }
    } catch (e: Exception) {
        "unknown"
    }

    /** The screen shown instead of the app on a device a native library refused: its reason. */
    private fun showDeviceUnsupported(reason: String) {
        val app = applicationInfo.loadLabel(packageManager).toString()
        val pad = (24 * resources.displayMetrics.density).toInt()
        val column = android.widget.LinearLayout(this).apply {
            orientation = android.widget.LinearLayout.VERTICAL
            gravity = android.view.Gravity.CENTER
            setPadding(pad, pad, pad, pad)
        }
        fun line(text: String, size: Float, color: Int) = android.widget.TextView(this).apply {
            this.text = text
            textSize = size
            setTextColor(color)
            gravity = android.view.Gravity.CENTER
            setPadding(0, pad / 2, 0, pad / 2)
        }
        column.addView(line("$app can't run on this device", 22f, android.graphics.Color.WHITE))
        column.addView(line(reason, 16f, android.graphics.Color.LTGRAY))
        column.addView(android.widget.Button(this).apply {
            text = "Close"
            setOnClickListener { finishAndRemoveTask() }
        })
        // Inside rootLayout, which keeps it clear of the system bars; scrollable, so Close stays
        // reachable with a long reason or large text.
        rootLayout.addView(android.widget.ScrollView(this).apply {
            isFillViewport = true
            setBackgroundColor(android.graphics.Color.BLACK)
            addView(column)
        })
    }

    /**
     * Load the native library and run the compiled TypeScript main() on the UI thread.
     * Called after permissions are resolved (granted or denied).
     */
    private fun startNative() {
        if (nativeStarted) return
        nativeStarted = true

        // Load optional native libraries (e.g. hone-editor) before perry_app
        // so their JNI_OnLoad initializes before symbols are resolved
        try { System.loadLibrary("hone_editor_android") } catch (_: UnsatisfiedLinkError) {}

        // Load the native library (the compiled Perry app)
        System.loadLibrary("perry_app")

        // A linked native library (a GPU engine, say) may refuse this device before any app
        // code runs; the app is then not started and a screen gives the library's reason.
        val unsupported = PerryBridge.nativeDeviceUnsupportedReason(filesDir.absolutePath, versionCode())
        if (unsupported != null) {
            showDeviceUnsupported(unsupported)
            return
        }

        // Initialize JNI cache on the UI thread first
        PerryBridge.nativeInit()

        // Run the compiled TypeScript main() right here, on the UI thread.
        // Every later JS entry — widget callbacks, the timer pump, deep links,
        // GC pump steps — also runs on the UI thread, and the runtime's
        // per-thread state (arena, shadow stack, agent pointer block, shape
        // directory, …) is only valid on the thread that ran main(). Running
        // main() on a separate `perry-native` thread left callbacks executing
        // against a second, half-initialised copy of that state (#1160 class:
        // "Invalid native property owner", vanishing strings, FORTIFY aborts
        // once the error path exits the process). App() does not block on
        // Android, so main() returns as soon as the initial UI is built.
        PerryBridge.nativeMain()
    }

    override fun onResume() {
        super.onResume()
        PerryBridge.forwardMapsLifecycle("resume")
    }

    override fun onPause() {
        super.onPause()
        PerryBridge.forwardMapsLifecycle("pause")
    }

    override fun onLowMemory() {
        super.onLowMemory()
        PerryBridge.forwardMapsLifecycle("lowMemory")
        // #6184: a system low-memory notice is the last warning before the
        // low-memory killer targets us → force a full collect + trigger clamp.
        forwardMemoryPressure(2)
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        // #6184 (2026-07-09 GC audit): map Android trim levels onto the GC
        // memory-pressure API. RUNNING_CRITICAL (imminent kill while running)
        // and COMPLETE / MODERATE (background, high reclaim priority) are the
        // severe levels → full collect + trigger clamp (2). Every lighter
        // trim (RUNNING_LOW / RUNNING_MODERATE / BACKGROUND / UI_HIDDEN) is
        // advisory → minor collect (1). The constants aren't monotonic by
        // severity, so match the severe set explicitly rather than by range.
        val pressure = when (level) {
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL,
            ComponentCallbacks2.TRIM_MEMORY_COMPLETE,
            ComponentCallbacks2.TRIM_MEMORY_MODERATE -> 2
            else -> 1
        }
        forwardMemoryPressure(pressure)
    }

    /// Forward an OS memory-pressure signal to the native GC. Guarded against
    /// UnsatisfiedLinkError because a warning can arrive before the native
    /// library finishes loading (permission gate / cold start).
    private fun forwardMemoryPressure(level: Int) {
        try {
            PerryBridge.nativeMemoryPressure(level)
        } catch (_: UnsatisfiedLinkError) {
            // Native library not loaded yet — the arena isn't live, nothing
            // to collect.
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        PerryBridge.forwardMapsLifecycle("destroy")
        PerryBridge.nativeShutdown()
    }

    // System Back (button or gesture): the app's `onBackPressed` handler runs
    // first; it returns true when it popped its own navigation.
    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        val handled = try {
            PerryBridge.nativeBackPressed()
        } catch (_: UnsatisfiedLinkError) {
            false
        }
        if (!handled) super.onBackPressed()
    }

    // Issue #1864: continuous keyboard events. Forward every hardware key
    // event to the native dispatcher BEFORE letting the system handle it,
    // so onKeyDown/onKeyUp fire even for keys the app doesn't otherwise
    // intercept. `super.dispatchKeyEvent` still runs so EditText / focus
    // navigation keep working.
    override fun dispatchKeyEvent(event: android.view.KeyEvent): Boolean {
        try {
            PerryBridge.nativeDispatchKey(
                event.keyCode,
                event.action,
                event.metaState,
                event.repeatCount,
            )
        } catch (_: UnsatisfiedLinkError) {
            // Native lib not loaded yet (key arrived during early startup).
        }
        return super.dispatchKeyEvent(event)
    }
}
