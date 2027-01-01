//go:build native

package main

import (
	"archive/zip"
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
)

// nativeAsset is the native build inside a release. A release without it is not offered, because the
// other files in there are the Wails app.
const nativeAsset = "mew-native.zip"

// maxNativeBytes bounds the download and what is unpacked from it.
const maxNativeBytes = 200 << 20

// nativeFiles are swapped together: the window and the helper of two versions may not understand each other.
var nativeFiles = []string{"mew-native.exe", "mew-helper.exe"}

func init() { neededAssets = []string{nativeAsset} }

// updateNative fetches the newest build and puts it in place of the running one. Windows lets a running
// program be renamed, so no separate updater is needed; the window restarts itself afterwards.
func (a *App) updateNative() error {
	exe, err := os.Executable()
	if err != nil {
		return fmt.Errorf("could not find the running executable: %v", err)
	}
	rel, err := fetchLatestRelease()
	if err != nil {
		return err
	}
	if rel == nil {
		return errors.New("no newer release is available")
	}
	if !versionNewer(strings.TrimPrefix(rel.TagName, "v"), currentVersion) {
		return fmt.Errorf("MEW is already up to date (v%s)", currentVersion)
	}
	data, err := downloadNative(rel.asset(nativeAsset))
	if err != nil {
		return err
	}
	files, err := unpackNative(data)
	if err != nil {
		return err
	}
	return swapNative(filepath.Dir(exe), files)
}

func downloadNative(asset *ghAsset) ([]byte, error) {
	if !allowedUpdateURL(asset.DownloadURL) {
		return nil, errors.New("the new build is not published on GitHub")
	}
	want, ok := strings.CutPrefix(strings.ToLower(asset.Digest), "sha256:")
	if !ok || want == "" {
		return nil, errors.New("the new build has no checksum to verify it with")
	}
	resp, err := downloadClient.Get(asset.DownloadURL)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("download failed (HTTP %d)", resp.StatusCode)
	}
	data, err := io.ReadAll(io.LimitReader(resp.Body, maxNativeBytes))
	if err != nil {
		return nil, err
	}
	if sum := sha256.Sum256(data); hex.EncodeToString(sum[:]) != want {
		return nil, errors.New("the downloaded build does not match its published checksum")
	}
	return data, nil
}

func unpackNative(data []byte) (map[string][]byte, error) {
	r, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil {
		return nil, fmt.Errorf("the downloaded build cannot be opened: %v", err)
	}
	files := map[string][]byte{}
	for _, name := range nativeFiles {
		f, err := r.Open(name)
		if err != nil {
			return nil, fmt.Errorf("the downloaded build has no %s", name)
		}
		content, err := io.ReadAll(io.LimitReader(f, maxNativeBytes))
		f.Close()
		if err != nil {
			return nil, err
		}
		if !bytes.HasPrefix(content, []byte("MZ")) {
			return nil, fmt.Errorf("%s in the downloaded build is not a program", name)
		}
		files[name] = content
	}
	return files, nil
}

// swapNative writes every new file before it touches an old one, and puts the old ones back when a step fails.
func swapNative(dir string, files map[string][]byte) (err error) {
	var undo []func()
	defer func() {
		for _, name := range nativeFiles {
			os.Remove(filepath.Join(dir, name+".new"))
		}
		if err != nil {
			for i := len(undo) - 1; i >= 0; i-- {
				undo[i]()
			}
			err = fmt.Errorf("the new build could not be put in place, so the current one was kept: %v", err)
		}
	}()
	for _, name := range nativeFiles {
		if err := os.WriteFile(filepath.Join(dir, name+".new"), files[name], 0o755); err != nil {
			return err
		}
	}
	removeOldNative(dir)
	for _, name := range nativeFiles {
		path := filepath.Join(dir, name)
		if err := os.Rename(path, path+".old"); err != nil {
			return err
		}
		undo = append(undo, func() {
			os.Remove(path)
			os.Rename(path+".old", path)
		})
		if err := os.Rename(path+".new", path); err != nil {
			return err
		}
	}
	return nil
}

// removeOldNative deletes what the last update replaced. It fails quietly while that build is still closing;
// the next start tries again.
func removeOldNative(dir string) {
	for _, name := range nativeFiles {
		os.Remove(filepath.Join(dir, name+".old"))
	}
}
