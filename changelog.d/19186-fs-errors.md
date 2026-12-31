File system, UDP and pipe errors carry the code, number, path and address that
Node gives. `opendir({ recursive: true })` lists every level, `realpath` names
the part of the path that is missing, and `readFile` opens with the flag it is
given. On Windows a file is no directory (`ENOTDIR`) and no link (`EINVAL`), a
directory opens for reading, `nlink` is the real count, and `fs.constants` has
the names and numbers of Windows.
