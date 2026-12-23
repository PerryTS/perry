**fix(fs):** the calls that read into or write from a buffer accept a Buffer, a typed array or a `DataView`, count its bytes, and reject any other value with Node's error.
