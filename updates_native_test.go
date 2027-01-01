//go:build native

package main

import (
	"archive/zip"
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func nativeZip(t *testing.T, files map[string]string) []byte {
	var buf bytes.Buffer
	w := zip.NewWriter(&buf)
	for name, text := range files {
		f, err := w.Create(name)
		if err != nil {
			t.Fatal(err)
		}
		f.Write([]byte(text))
	}
	w.Close()
	return buf.Bytes()
}

func TestNativeUpdateDownloadIsVerified(t *testing.T) {
	data := nativeZip(t, map[string]string{"mew-native.exe": "MZnew", "mew-helper.exe": "MZnew"})
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) { w.Write(data) }))
	defer srv.Close()
	sum := sha256.Sum256(data)
	good := "sha256:" + hex.EncodeToString(sum[:])

	if _, err := downloadNative(&ghAsset{DownloadURL: srv.URL, Digest: good}); err == nil {
		t.Fatal("a build from outside GitHub was accepted")
	}
	t.Setenv("MEW_RELEASE_API", srv.URL)
	if _, err := downloadNative(&ghAsset{DownloadURL: srv.URL, Digest: good}); err != nil {
		t.Fatal(err)
	}
	for _, digest := range []string{"", "sha256:", "sha256:" + strings.Repeat("0", 64)} {
		if _, err := downloadNative(&ghAsset{DownloadURL: srv.URL, Digest: digest}); err == nil {
			t.Fatalf("digest %q was accepted", digest)
		}
	}
	for _, bad := range []map[string]string{{"mew-native.exe": "MZ"}, {"mew-native.exe": "MZ", "mew-helper.exe": "<html>"}} {
		if _, err := unpackNative(nativeZip(t, bad)); err == nil {
			t.Fatalf("%v was accepted", bad)
		}
	}
}

func TestNativeUpdateSwapsBothOrNeither(t *testing.T) {
	dir := t.TempDir()
	state := func() string {
		out := ""
		for _, name := range nativeFiles {
			data, _ := os.ReadFile(filepath.Join(dir, name))
			out += fmt.Sprintf("%s ", data)
		}
		return out
	}
	files := map[string][]byte{"mew-native.exe": []byte("new"), "mew-helper.exe": []byte("new")}
	for _, name := range nativeFiles {
		os.WriteFile(filepath.Join(dir, name), []byte("old"), 0o755)
	}
	// A folder in the way makes the second swap fail after the first one worked.
	blocked := filepath.Join(dir, "mew-helper.exe.old", "x")
	os.MkdirAll(blocked, 0o755)
	if err := swapNative(dir, files); err == nil || state() != "old old " {
		t.Fatalf("a failed swap left %q, err %v", state(), err)
	}
	os.RemoveAll(filepath.Dir(blocked))
	if err := swapNative(dir, files); err != nil || state() != "new new " {
		t.Fatalf("got %q, err %v", state(), err)
	}
	removeOldNative(dir)
	if left, _ := os.ReadDir(dir); len(left) != 2 {
		t.Fatalf("leftovers: %v", left)
	}
}
