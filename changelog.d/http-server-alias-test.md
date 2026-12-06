Test-only: `http.Server.call(this)` constructs on its receiver and no longer aliases a handle, so the native-alias read test uses `https.Server`, the class that still does.
