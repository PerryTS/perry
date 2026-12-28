#!/usr/bin/env bash
# Git Bash's Perl lacks modules that OpenSSL Configure imports.
set -euo pipefail
while IFS= read -r perl_exe; do
  perl_exe=${perl_exe%$'\r'}
  [[ -n "$perl_exe" ]] || continue
  if "$(cygpath -u "$perl_exe")" -MIPC::Cmd -MPod::Usage -MLocale::Maketext::Simple -e1 2>/dev/null; then
    printf '%s\n' "$perl_exe"
    exit 0
  fi
done < <(where.exe perl 2>/dev/null; echo 'C:\Strawberry\perl\bin\perl.exe')
echo "::error::no complete Windows Perl for vendored OpenSSL Configure" >&2
exit 1
