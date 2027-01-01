//go:build native

// mew-helper runs MEW's Go code for the native window. It reads one JSON call per line on stdin:
//
//	{"id":1,"method":"PortPack","args":[{"$file":"C:\\pack.zip"},"pack.zip"]}
//
// and writes {"id":1,"value":...} or {"id":1,"error":"..."} plus MEW's events on stdout. It exits when
// stdin closes, so it never outlives the window. "serve" is the app's long-lived helper; "job" skips
// Discord and prefetching, for one heavy task whose memory should go back to Windows afterwards.
package main

import (
	"bufio"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"reflect"

	wailsRuntime "github.com/wailsapp/wails/v2/pkg/runtime"
)

type call struct {
	ID     uint64            `json:"id"`
	Method string            `json:"method"`
	Args   []json.RawMessage `json:"args"`
}

func main() {
	// Stdout carries only JSON; stray prints from the converter go to stderr.
	wailsRuntime.Out = os.Stdout
	os.Stdout = os.Stderr

	app := NewApp(false)
	if len(os.Args) == 2 && os.Args[1] == "serve" {
		app.startup(context.Background())
		defer app.shutdown(context.Background())
	} else {
		app.ctx = context.Background()
		app.GetSettings()
	}

	in := bufio.NewReader(os.Stdin)
	for {
		line, err := in.ReadBytes('\n')
		if err != nil {
			return
		}
		var c call
		if err := json.Unmarshal(line, &c); err != nil {
			fmt.Fprintln(os.Stderr, "bad call:", err)
			continue
		}
		go func() {
			reply := map[string]interface{}{"id": c.ID}
			if value, err := invoke(app, c); err != nil {
				reply["error"] = err.Error()
			} else {
				reply["value"] = value
			}
			wailsRuntime.Send(reply)
		}()
	}
}

func invoke(app *App, c call) (value interface{}, err error) {
	defer func() {
		if p := recover(); p != nil {
			err = fmt.Errorf("%s crashed: %v", c.Method, p)
		}
	}()
	if c.Method == "StartUpdate" {
		// It would replace this helper with a release of the Wails app.
		return nil, errors.New("the native version cannot update itself yet; get new builds from GitHub")
	}
	m := reflect.ValueOf(app).MethodByName(c.Method)
	if !m.IsValid() || m.Type().NumIn() != len(c.Args) {
		return nil, fmt.Errorf("no method %s with %d arguments", c.Method, len(c.Args))
	}
	in := make([]reflect.Value, len(c.Args))
	for i, raw := range c.Args {
		// A file passed by itself goes straight to the method: packs can be gigabytes, and encoding one takes four copies.
		var file struct {
			Path string `json:"$file"`
		}
		if m.Type().In(i) == reflect.TypeFor[[]byte]() && json.Unmarshal(raw, &file) == nil && file.Path != "" {
			data, err := os.ReadFile(file.Path)
			if err != nil {
				return nil, err
			}
			in[i] = reflect.ValueOf(data)
			continue
		}
		if raw, err = inlineFiles(raw); err != nil {
			return nil, err
		}
		arg := reflect.New(m.Type().In(i))
		if err := json.Unmarshal(raw, arg.Interface()); err != nil {
			return nil, fmt.Errorf("%s argument %d: %v", c.Method, i+1, err)
		}
		in[i] = arg.Elem()
	}
	for _, out := range m.Call(in) {
		if e, ok := out.Interface().(error); ok {
			return nil, e
		}
		if out.Type() != reflect.TypeFor[error]() {
			value = out.Interface()
		}
	}
	return value, nil
}

// inlineFiles swaps every {"$file": path} for that file's contents, so the window never has to load it.
func inlineFiles(raw json.RawMessage) (json.RawMessage, error) {
	var v interface{}
	if len(raw) == 0 || (raw[0] != '{' && raw[0] != '[') {
		return raw, nil
	}
	if err := json.Unmarshal(raw, &v); err != nil {
		return nil, err
	}
	found := false
	var walk func(interface{}) (interface{}, error)
	walk = func(v interface{}) (interface{}, error) {
		var err error
		switch t := v.(type) {
		case map[string]interface{}:
			if path, ok := t["$file"].(string); ok && len(t) == 1 {
				found = true
				data, err := os.ReadFile(path)
				return base64.StdEncoding.EncodeToString(data), err
			}
			for k := range t {
				if t[k], err = walk(t[k]); err != nil {
					return nil, err
				}
			}
		case []interface{}:
			for i := range t {
				if t[i], err = walk(t[i]); err != nil {
					return nil, err
				}
			}
		}
		return v, nil
	}
	v, err := walk(v)
	if err != nil || !found {
		return raw, err
	}
	return json.Marshal(v)
}
