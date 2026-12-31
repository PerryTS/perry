Build: the git commit reported in `PERRY_VERIFY_FACTS` reports is now held by
the perry crate, not compiled into perry-codegen, so a new commit no longer
recompiles the code generator. `PERRY_BUILD_COMMIT` names the commit where
git is not available.
