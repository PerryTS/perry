- **`stream.pipeline()` into `fs.WriteStream`.** A pipeline from a function
  (generator) source into an `fs.createWriteStream` destination rejected with
  `ERR_METHOD_NOT_IMPLEMENTED`. It now writes every chunk through the fs
  stream and settles once that stream finishes, as in Node.
