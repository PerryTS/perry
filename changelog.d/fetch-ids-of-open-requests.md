- fix(fetch): the id of a `Request`, `Response`, `Headers` or stream is used again only when
  the program can no longer reach the object that has it.
- fix(streams): a web stream that the program drops is collected.
