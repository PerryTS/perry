# Testing a user interface (Geisterhand)

Geisterhand puts a small web server into your [`perry/ui`](../ui/overview.md) app. A test script can then click,
type and take screenshots with plain HTTP requests. It works on macOS, iOS, Android, Linux and Windows.

```bash
perry compile app.ts -o app --enable-geisterhand
./app &
curl http://127.0.0.1:7676/widgets               # every widget and its number
curl -X POST http://127.0.0.1:7676/click/3       # click number 3
curl http://127.0.0.1:7676/screenshot -o now.png
```

`http://127.0.0.1:7676/` in a browser shows the widgets on a page. `--geisterhand-port 9090` takes another port and
turns Geisterhand on as well. Both flags also work with `perry run`.

**Never give such a build to users.** Everyone on the same network can reach the server and control the app;
it does not ask for a password. An app built without the flag contains nothing of it.

**You need Perry's source code and Rust.** The first build compiles the parts for Geisterhand with Cargo. If
Perry does not find its source code, set `PERRY_WORKSPACE_ROOT`.

## A test script

```bash
#!/bin/bash
set -e
perry compile app.ts -o testapp --enable-geisterhand
./testapp &
trap "kill $!" EXIT

url=http://127.0.0.1:7676
curl -s --retry 20 --retry-connrefused --retry-delay 1 $url/health
curl -s -X POST $url/wait -d '{"label":"Save","timeout":5000}'

save=$(curl -s "$url/widgets?label=Save" | jq '.[0].handle')
curl -s -X POST $url/click/$save
curl -s $url/screenshot -o after.png
```

Look a widget up by its label, as here: the numbers can change when the app changes. The complete
[demo app](https://github.com/PerryTS/perry/blob/main/docs/examples/ui/testing/geisterhand_demo.ts) has one widget of
each kind.

## Requests

An answer is JSON, except for `/screenshot`. An error is `{"error": "…"}` with status 400, 404 or 408.

| Request | Body | What it does |
|---|---|---|
| `GET /health` | | Answers when the app is ready. |
| `GET /widgets` | | All widgets. `?label=Save` and `?type=button` filter, `?tree=true` gives the tree. |
| `GET /value/<n>` | | The value of a widget. |
| `GET /screenshot` | | The window as PNG. |
| `POST /wait` | `{"label": "Save", "timeout": 5000}` | Waits until such a widget exists, in milliseconds. |
| `POST /click/<n>`, `/doubleclick/<n>`, `/hover/<n>` | | |
| `POST /type/<n>` | `{"text": "hello"}` | Fills a text field. |
| `POST /slide/<n>` | `{"value": 0.75}` | Moves a slider. |
| `POST /select/<n>` | `{"index": 2}` | Chooses in a picker. |
| `POST /toggle/<n>` | | Calls the handler of the switch with `true`, always. |
| `POST /scroll/<n>` | `{"x": 0, "y": 100}` | |
| `POST /key` | `{"shortcut": "s"}` | Runs the menu item with this shortcut. |
| `POST /state/<n>` | `{"value": 42}` | Sets a `State` directly. |
| `POST /style/<n>` | | Changes the look of a widget. |
| `POST /chaos/start` | `{"interval_ms": 200}` | Uses random widgets until `POST /chaos/stop`. `GET /chaos/status` counts. |

In `/widgets`, `widget_type` is 0 button, 1 text field, 2 slider, 3 switch, 4 picker, 5 menu item, 6 shortcut,
7 table, 8 scroll view. `callback_kind` is 0 click, 1 change, 2 submit, 3 hover, 4 double click, 5 focus. A widget
with two handlers appears twice.

## Phones

- **iOS simulator:** the address is the same as on the Mac.
- **iPhone or iPad:** use the address of the device in your network.
- **Android:** the app needs the permission `INTERNET`. Then run `adb forward tcp:7676 tcp:7676`.

## If it does not work

- **No connection:** look for `[geisterhand] listening on` in the output of the app, and whether another program
  uses the port.
- **A widget is missing:** the window was not ready. Use `/wait`.
- **An empty screenshot:** the app did not answer within five seconds, or its window is minimized.
