# perry-ffi

The stable interface between [Perry](https://github.com/PerryTS/perry) and native bindings written in Rust.
A binding depends on this crate and never on `perry-runtime`, whose layouts change without notice.

- [Write a native binding](https://perryts.github.io/perry/native-libraries/authoring-guide.html) is the guide,
  with a complete example.
- [Functions for bindings](https://perryts.github.io/perry/native-libraries/abi.html) lists what the crate has: strings,
  arrays, objects, closures, promises, handles and roots for the garbage collector.
- [The manifest](https://perryts.github.io/perry/native-libraries/manifest-v1.html) describes `perry.nativeLibrary` in
  `package.json`.

The crate has a version of its own, not that of Perry. A change that breaks a function here gets a new minor version while
it is below 1.0, whatever `perry-runtime` does.

The feature `runtime-link` is off. It links the runtime into the tests of the bindings in this repository. Leave it off in
your binding: Perry links the runtime into the program.
