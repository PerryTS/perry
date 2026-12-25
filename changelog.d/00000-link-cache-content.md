**A rebuild whose objects did not change no longer runs the linker.** The link cache named each object by the path of
the compile's own temporary directory, so it never hit in a second process. It now names an object by its place and
content. The static shape seeds, the atom image and the missing-symbol scan are kept beside it and reused for equal
inputs. `PERRY_INCR_VERIFY=1` recomputes every reused result and stops on a difference.
