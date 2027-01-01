# Sourced: the shell and its children get a temporary folder that goes with the shell.
# In /tmp, since a socket path below the long TMPDIR of macOS may not fit.
TMPDIR="$(mktemp -d /tmp/perry-tests.XXXXXX)"
export TMPDIR TEMP="$TMPDIR" TMP="$TMPDIR"
trap 'rm -rf "$TMPDIR"' EXIT
