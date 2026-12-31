# MEW native

MEW's window in Rust and egui, without a browser. The Go code in the folder above does the work: `mew-helper.exe`
is that same code built with the `native` tag (see `main_native.go`), with `wails/` standing in for Wails.

    pwsh native/build.ps1      # both programs, into native/dist
    cargo test                 # in this folder

The two programs have to stay in the same folder. Heavy tasks run in a second helper that exits when they finish,
so their memory goes back to Windows.

Settings are shared with the Wails app. Looks (hue, backdrop, font and so on) are kept in
`%LOCALAPPDATA%\mew\Settings\appearance.json`, because the Wails app keeps them in browser storage; its
Appearance page can export them to a file that this one imports. Custom CSS has no meaning here.
