### Fixed

- `perry publish` for Android, Linux, Windows and web no longer reads, prompts for, uploads or saves Apple signing and App Store Connect credentials, and does not export a certificate from the macOS Keychain. Only macOS, iOS, visionOS, tvOS and watchOS do. The `--apple-*`, `--certificate` and `--provisioning-profile` flags are ignored for the other targets, and one line on stderr names them.
