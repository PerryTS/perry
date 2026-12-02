The Linux-only N3 churn test in `perry-ext-net` reads its chunk in an unsafe block, so the test target compiles on Linux (missed by #15744).
