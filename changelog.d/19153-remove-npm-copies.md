**Breaking:** Perry no longer carries its own copies of the npm packages
`argon2`, `bcrypt`, `sharp`, `better-sqlite3` and `@parcel/watcher`. A program
that imports one uses the original from npm: install it and name it in
`perry.nativeAddons` and `perry.compilePackages` of package.json. Without those
lines the build stops and prints them. Ship the folder `<program>.perry-native`
next to the program. These packages do not work on iOS, Android, the web, WASI
or in a fully static program; the build says so there. `node:sqlite`,
`bun:sqlite` and the `argon2` and `scrypt` of `node:crypto` stay. The variables
`PERRY_BS3_OWNER` and `PERRY_REQUIRE_FAITHFUL_BINDINGS` are gone.
