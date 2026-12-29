# Sourced by the scripts that start other tools of this repository.
#
# On Windows `python3` is the Store's empty alias and Python reads text in the
# ANSI code page. Tools start `python3` both from Bash and through
# CreateProcess, so it has to be a real `.exe`: the launcher of a virtual
# environment that sees the packages of the installed Python. Needs $ROOT.
case "$(uname -s) $(command -v python3 || echo /WindowsApps/)" in
  MINGW*/WindowsApps/* | MSYS*/WindowsApps/*)
    if ! python3 -c '' </dev/null >/dev/null 2>&1; then
      python3_dir="$ROOT/target/python3"
      if [[ ! -x "$python3_dir/Scripts/python3.exe" ]]; then
        python -m venv --without-pip --system-site-packages "$python3_dir" &&
          cp "$python3_dir/Scripts/python.exe" "$python3_dir/Scripts/python3.exe"
      fi
      export PATH="$python3_dir/Scripts:$PATH"
    fi
    ;;
esac
export PYTHONUTF8=1
