`fs.mkdtemp`, `fs.mkdtempSync` and `fs.promises.mkdtemp` append six characters
from `[A-Za-z0-9]` to the prefix, as Node does. They appended about 22
hexadecimal digits, which made Unix socket paths built under a temporary
directory exceed `sun_path` on macOS (`listen EINVAL`).
The directory is created with mode `0700`, and an error names the
`<prefix>XXXXXX` template, also as Node does.
