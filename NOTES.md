# MEW — build, test, lint notes

MEW is a Wails v2 desktop app: a Go backend (`main` package at the repo root, plus
the download clients in `internal/`) and a Vue 3 + Vite frontend in `frontend/`. Target platform
is Windows (the Discord IPC code is Windows-only via `golang.org/x/sys/windows`);
from another OS, build and vet with `GOOS=windows`.

## Toolchain (as found on this machine)

- Go 1.26.5 windows/amd64 (`go.mod` requires `go 1.26.5`)
- Node v24.15.0 / npm 11.12.1
- Wails CLI is **not** installed here, so `wails build` cannot run locally.
  `go build ./...` / `go vet ./...` are the checks used instead; CI
  (`.github/workflows/release.yml`, on `v*` tags) runs `wails build` on
  windows-latest with Go 1.26 and Node 20.

## Commands

Build (Go):

```bash
go build ./...
```

Static analysis / linter:

```bash
go vet ./...
```

There is no Go test suite; it was removed after the audit in `ISSUES.md`.

Formatting check:

```bash
gofmt -l .
```

> NOTE: this clone has CRLF line endings in the working tree (see
> `.gitattributes`, which only marks `*.uidx` as binary), so `gofmt -l` lists
> nearly every Go file even though the committed content is gofmt-clean. To get a
> real answer use `gofmt -l` after normalising, e.g.
> `git ls-files '*.go' | xargs -I{} sh -c 'tr -d "\r" < {} > /tmp/x.go && gofmt -l /tmp/x.go'`.
> This is a repository line-ending artifact, not a code issue.

Frontend:

```bash
cd frontend
npm install
npm run build        # vite build (also what wails build runs)
```

Dependency audit:

```bash
cd frontend && npm audit
go list -m all | tail -n +2   # no go.mod advisories tool installed; see ISSUES.md
```
