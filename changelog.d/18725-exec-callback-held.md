An `exec` callback that only the running child holds is no longer freed before it is called when the last pipe closes after the exit.
