### Fixed

- `perry publish web` no longer reads, prompts for, uploads or saves Apple signing and App Store Connect credentials, and does not export a certificate from the macOS Keychain; the `--apple-*`, `--certificate` and `--provisioning-profile` flags are ignored for `web`.
