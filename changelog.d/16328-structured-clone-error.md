- **`structuredClone` of an Error keeps a short message.** A message or stack
  of five bytes or fewer is stored inline and was dropped by the host codec.
