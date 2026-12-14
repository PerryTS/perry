`--lockdown`, the per-package capability policy and the `perry audit --sbom`
stdlib map now see call sites inside closures and in every class member
(constructor, accessors, static members, field initializers, computed members,
decorators). Before, `setTimeout(() => execSync("ls"))` or a `child_process`
call in a constructor compiled under `--lockdown` without a violation. The SBOM
also records the specialized `child_process.*` and `net.*` calls it skipped.
