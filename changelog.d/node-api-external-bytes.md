The bytes of an external Buffer or ArrayBuffer that a native addon creates count
as external memory until their finalizer is queued. A program that receives many
of them (`sharp(...).toBuffer()` in a loop) now collects them while it runs and
no longer grows until exit.
