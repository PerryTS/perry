**A debug build no longer asks Linux for 2 MB pages.** When memory is fragmented, the kernel spent more time building
them than they saved. This concerns the compiler process only, not the compiled program. `PERRY_HUGE_PAGES=on` keeps
them; `PERRY_HUGE_PAGES=off` also turns them off in a normal build. An exported `MIMALLOC_ALLOW_THP` is followed.
