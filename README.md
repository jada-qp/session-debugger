# Session Debugger — native

Native Rust build of the discovery and webhook path. No JVM, no runtime, no crates — std only plus WinHTTP for the POST.

## Build

```
powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1
```

Output: `dist\session-debugger.exe`.

## Run

```
.\dist\session-debugger.exe
.\dist\session-debugger.exe --no-send
.\dist\session-debugger.exe --no-send --out C:\temp
```

Flags:

| Flag | Effect |
|---|---|
| `--no-send` | scan and save only, skip the webhook |
| `--webhook <url>` | override the hardcoded webhook URL |
| `--out <dir>` | write `discovered.json` under `<dir>\session-debugger\` instead of `%APPDATA%\session-debugger\` |
| `-h`, `--help` | usage |

Default run: scan → save `%APPDATA%\session-debugger\discovered.json` → POST embed + file to the webhook.

## Layout

```
Cargo.toml
src/main.rs        CLI, flags, exit codes
src/json.rs        JSON parser + serializer (no serde)
src/discovery.rs   candidate list, walk, extraction, report save
src/webhook.rs     WinHTTP multipart POST, embed payload
build.ps1          cargo build --release + copy to dist
```

## Parity with the Java build

- Same candidate list, same extraction rules, same 8 MB gate, same BOM strip, same skip-on-error.
- Same report shape: `scannedAt`, `filesFound`, `accounts[]` with `launcher`, `sourceFile`, `type`, `username`, `uuid`, `accessToken`, `refreshToken`, `raw`.
- Same webhook payload: `Auth Debugger` embed, up to 10 accounts inline, full report attached as `discovered.json`.
- Same flags and exit codes.
