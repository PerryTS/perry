`util.inspect`: `sorted` orders the printed entries as Node does, symbols, Maps and Sets included, and takes a
comparison function; `depth: -1` names the value alone; an empty array, Map or Set past the depth prints as empty.
Stream readers, stream writers, `CompressionStream`, `DecompressionStream`, `TextEncoderStream` and
`TextDecoderStream` print their class name and fields. `console.table` of a Date, a RegExp or an Error prints its table.
