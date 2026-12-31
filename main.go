//go:build !native

package main

import (
	"embed"
	"fmt"
	"log"
	"os"
	"os/signal"
	"syscall"

	"github.com/wailsapp/wails/v2"
	"github.com/wailsapp/wails/v2/pkg/options"
	"github.com/wailsapp/wails/v2/pkg/options/assetserver"
)

//go:embed all:frontend/dist
var assets embed.FS

func main() {
	debug := false
	for _, arg := range os.Args[1:] {
		if arg == "--debug" {
			debug = true
			break
		}
	}

	if debug {
		allocConsole()
		debugConsoleEnabled = true
		log.SetOutput(os.Stderr)
		log.SetFlags(log.Ltime | log.Lshortfile)
		log.Println("Debug mode enabled")
	}

	app := NewApp(debug)

	c := make(chan os.Signal, 1)
	signal.Notify(c, os.Interrupt, syscall.SIGTERM)
	go func() {
		<-c
		fmt.Println("Received interrupt, cleaning up...")
		os.RemoveAll(getMewTempDir(""))
		os.Exit(0)
	}()
	defer os.RemoveAll(getMewTempDir(""))

	err := wails.Run(&options.App{
		Title:     "MEW",
		Width:     1200,
		Height:    800,
		MinWidth:  800,
		MinHeight: 600,
		// The frontend draws its own caption bar (drag region + window buttons).
		Frameless: true,
		AssetServer: &assetserver.Options{
			Assets: assets,
		},
		BackgroundColour: &options.RGBA{R: 237, G: 237, B: 237, A: 1},
		OnStartup:        app.startup,
		OnShutdown:       app.shutdown,
		Bind: []interface{}{
			app,
		},
		Debug: options.Debug{
			OpenInspectorOnStartup: debug,
		},
	})

	if err != nil {
		println("Error:", err.Error())
	}
}
