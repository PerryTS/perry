### Performance

- `for await` over a Readable takes about 8 % fewer instructions per chunk, and `write()` 1 to 5 % fewer: they cost again what they did before #18105 (#18165).
