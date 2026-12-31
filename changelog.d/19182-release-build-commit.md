Release: every build of a release is given the commit it is built from
(`PERRY_BUILD_COMMIT`), also inside the Linux containers. The Linux GNU build
stopped there because its image has no git.
