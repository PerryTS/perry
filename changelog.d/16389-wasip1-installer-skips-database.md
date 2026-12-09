- **wasip1: programs that only might load `node:sqlite` link.** The wasip1
  feature installer now skips `database*` features as it skips
  `compression*`, so a dependency that reaches `node:sqlite` on an untaken
  path (undici's SQLite cache store) no longer fails the link with an
  undefined `js_stdlib_install_database_sqlite`.
