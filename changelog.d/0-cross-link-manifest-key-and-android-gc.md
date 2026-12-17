Cross links: `--target linux-aarch64` and `--target linux-x86_64` now select the
`linux` entry of a package's `perry.nativeLibrary.targets` (they fell through to
`macos` and linked `-framework`); the manifest key is taken from the target's OS
triple. `--target android` no longer fails with `perry_realm: sh_link points to
discarded section` under `--gc-sections`: the static seed table the `perry_realm`
cells are linked to is retained with them.
