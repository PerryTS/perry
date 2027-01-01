A program built with `--source-root` that uses the `require` of `import.meta` starts on Windows. It threw `ERR_INVALID_FILE_URL_PATH`, because a file URL without a drive names no path there.
