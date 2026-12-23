- **zlib unit tests build streams again.** The `perry-ext-zlib` unit fixtures,
  including the 50,000-stream churn witness, never ran the runtime's feature
  installer, so no zlib stream could be built (`owned Gzip codec`). They now
  run it, as a linked program does before `main`.
