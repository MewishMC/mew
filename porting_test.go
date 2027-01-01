//go:build native

package main

import (
	"archive/zip"
	"bytes"
	"encoding/json"
	"io"
	"testing"
)

func TestBuildMcpackKeepsFilesAndRewritesManifest(t *testing.T) {
	t.Setenv("LOCALAPPDATA", t.TempDir())
	var in bytes.Buffer
	w := zip.NewWriter(&in)
	files := map[string]string{"manifest.json": `{"header":{"name":"A","description":"old"},"modules":[{}]}`, "textures/items/totem_of_undying.png": "totem", "textures/empty.txt": "", "a/b.txt": "hello hello hello"}
	for name, text := range files {
		f, _ := w.Create(name)
		io.WriteString(f, text)
	}
	w.Close()

	out, err := NewApp(false).buildMcpackBytes(in.Bytes(), "a.zip", "new")
	if err != nil {
		t.Fatal(err)
	}
	r, err := zip.NewReader(bytes.NewReader(out), int64(len(out)))
	if err != nil {
		t.Fatal(err)
	}
	got := map[string]string{}
	for _, f := range r.File {
		rc, err := f.Open()
		if err != nil {
			t.Fatal(err)
		}
		// Reading to the end also checks the checksum.
		data, err := io.ReadAll(rc)
		if err != nil {
			t.Fatal(f.Name, err)
		}
		got[f.Name] = string(data)
	}
	if got["textures/items/totem.png"] != "totem" || got["a/b.txt"] != files["a/b.txt"] || len(got) < len(files) {
		t.Fatalf("files were lost or changed: %v", got)
	}
	var m struct {
		Header struct{ Name, Description string }
	}
	if json.Unmarshal([]byte(got["manifest.json"]), &m) != nil || m.Header.Description != "new" {
		t.Fatalf("manifest was not rewritten: %s", got["manifest.json"])
	}
}
