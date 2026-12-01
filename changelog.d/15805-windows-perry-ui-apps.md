Windows: perry/ui apps run. They no longer crash at launch (a second
perry-runtime from the UI staticlib shifted the atom table), `fetch()`
completes, TextField/SecureField/TextArea/Picker change callbacks and the
bottom navigation fire, stacks support fillEqually and cross-axis alignment,
and buttons, fields, scroll views and SF Symbol images look as on macOS.
Preferences and the keychain are per app (`%APPDATA%\Perry\<exe>`, keychain
encrypted with DPAPI), and `getLocale()` follows the Windows language when
LANG is unset (Start menu and MSIX launches).
