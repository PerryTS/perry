- **Android: `<uses-feature>` lines from native libraries.** A
  `perry.nativeLibrary` package can list `targets.android.uses_features`
  (`name`, optional `version`, and `required`, which defaults to true).
  `perry run android` splices them into `AndroidManifest.xml` before
  `<application>`, so a library that needs, say, Vulkan 1.1 keeps the app
  off devices without it in the store. A name the manifest already declares
  is left alone. Names and versions are validated before they reach the XML.
