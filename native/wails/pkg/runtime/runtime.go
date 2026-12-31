// Package runtime stands in for Wails, so MEW's Go code runs without a browser window.
// Events become one JSON object per line on Out.
package runtime

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"sync"
)

type FileFilter struct{ DisplayName, Pattern string }

type OpenDialogOptions struct{ Title string }

type SaveDialogOptions struct {
	Title, DefaultFilename string
	Filters                []FileFilter
}

var (
	Out io.Writer = io.Discard
	mu  sync.Mutex
)

var errNoWindow = errors.New("the helper has no window")

// Send writes one JSON line.
func Send(v interface{}) {
	line, err := json.Marshal(v)
	if err != nil {
		line, _ = json.Marshal(map[string]string{"event": "error", "data": err.Error()})
	}
	mu.Lock()
	defer mu.Unlock()
	Out.Write(append(line, '\n'))
}

func EventsEmit(_ context.Context, event string, data ...interface{}) {
	var payload interface{}
	if len(data) > 0 {
		payload = data[0]
	}
	Send(map[string]interface{}{"event": event, "data": payload})
}

func OpenDirectoryDialog(context.Context, OpenDialogOptions) (string, error) { return "", errNoWindow }
func SaveFileDialog(context.Context, SaveDialogOptions) (string, error)      { return "", errNoWindow }

// The window opens links and closes itself when it sees these.
func BrowserOpenURL(ctx context.Context, url string) { EventsEmit(ctx, "open-url", url) }
func Quit(ctx context.Context)                       { EventsEmit(ctx, "quit") }
