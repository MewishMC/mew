package main

import (
	"archive/zip"
	"bytes"
	"errors"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strings"

	"github.com/kyarottoOwO/mew/internal/javaport"
)

// maxPackFile and maxPackTotal bound what a pack may unpack to, so a zip bomb
// ends in an error instead of using up the memory.
const (
	maxPackFile  = 256 << 20
	maxPackTotal = 2 << 30
)

func isBedrockPackFile(name string) bool {
	switch strings.ToLower(filepath.Ext(name)) {
	case ".mcpack", ".mcaddon", ".zip":
		return true
	}
	return false
}

// JavaVersions lists the releases PortPackToJava can write a pack for.
func (a *App) JavaVersions() []javaport.Version {
	return javaport.Versions
}

// PortPackToJava converts a Bedrock pack to one for the given Java release and
// returns the path of the .zip it wrote.
func (a *App) PortPackToJava(data []byte, fileName, version string) (string, error) {
	a.logDebug(fmt.Sprintf("PortPackToJava: called, file=%s, size=%d, version=%s", fileName, len(data), version))
	target, ok := javaport.FindVersion(version)
	if !ok {
		return "", fmt.Errorf("unknown Java version %q", version)
	}
	if err := a.acquirePort(); err != nil {
		return "", err
	}
	defer a.releasePort()

	if !isBedrockPackFile(fileName) {
		return "", fmt.Errorf("please provide a .mcpack or .zip file")
	}
	a.emitProgress("Porting", "Porting pack to Java "+target.Label+"...", "info", fileName, 0, 0)

	files, desc, err := readBedrockPack(data)
	if err != nil {
		logError(formatError(fmt.Sprintf("PortPackToJava could not read %s", fileName), err))
		return "", err
	}
	if desc == "" {
		desc = pcDisplayName(fileName)
	}
	result, err := javaport.Convert(files, javaport.Options{Version: target, Description: desc})
	if err != nil {
		logError(formatError(fmt.Sprintf("PortPackToJava failed for %s", fileName), err))
		return "", err
	}
	for _, name := range result.Skipped {
		logError(fmt.Sprintf("PortPackToJava: could not read %s in %s", name, fileName))
	}

	packed, err := zipFiles(result.Files)
	if err != nil {
		return "", fmt.Errorf("failed to build the Java pack: %v", err)
	}
	outDir := a.getOutputDir()
	if err := os.MkdirAll(outDir, os.ModePerm); err != nil {
		return "", fmt.Errorf("failed to create output directory: %v", err)
	}
	// The suffix keeps this from replacing the Java pack a Bedrock one was ported
	// from, or the same pack ported for another version.
	outFile := filepath.Join(outDir, pcBaseName(safeArchiveName(fileName))+"-java-"+target.ID+".zip")
	if err := writeOutputFile(outFile, packed); err != nil {
		return "", fmt.Errorf("failed to write output file in %s: %v", outDir, err)
	}
	a.logDebug(fmt.Sprintf("PortPackToJava: wrote %s", outFile))

	if a.getBoolSetting("autoOpenFolder") {
		a.OpenFolder(outDir)
	}
	message := filepath.Base(outFile)
	if n := len(result.Skipped); n > 0 {
		message += fmt.Sprintf(" (%d unreadable texture%s left out)", n, pcPlural(n))
	}
	a.emitProgress("Done", message, "success", fileName, 0, 0)
	a.AddRecentPack(filepath.Base(outFile), outFile)
	return outFile, nil
}

// PortPackToJavaFromURL is PortPackToJava for a download link.
func (a *App) PortPackToJavaFromURL(url, version string) (string, error) {
	if isFolderLink(url) {
		return "", errors.New("folder links only work for Java to Bedrock, in the Multi-Pack Porter. Paste a link to one pack")
	}
	data, filename, err := a.downloadPack(url)
	if err != nil {
		return "", err
	}
	if !isBedrockPackFile(filename) {
		a.emitProgress("Error", "Downloaded file is not a .mcpack or .zip", "error", "", 0, 0)
		return "", fmt.Errorf("downloaded file is not a Bedrock pack")
	}
	out, err := a.PortPackToJava(data, filename, version)
	if err != nil {
		a.emitProgress("Error", err.Error(), "error", "", 0, 0)
		return "", err
	}
	return out, nil
}

// readBedrockPack unpacks the pack's own files, keyed by path from its root,
// and the description in its manifest.
func readBedrockPack(data []byte) (map[string][]byte, string, error) {
	scan := pcScanPack(data)
	// A zip or .mcaddon that only wraps one .mcpack stands for that pack.
	if inner := scan.innerPack(); !scan.broken && scan.manifest == nil && inner != "" {
		packs := 0
		var entry *pcEntry
		for i := range scan.entries {
			e := &scan.entries[i]
			if strings.EqualFold(path.Ext(e.name), ".mcpack") && !e.dir && !isJunkPath(e.name) {
				packs++
				entry = e
			}
		}
		if packs != 1 {
			return nil, "", errors.New("this file holds several packs. Unzip it and port them one at a time")
		}
		innerData, err := readPackEntry(entry)
		if err != nil {
			return nil, "", fmt.Errorf("could not read %s: %v", entry.name, err)
		}
		scan = pcScanPack(innerData)
	}

	switch {
	case scan.broken:
		return nil, "", errors.New("this file is not a readable pack")
	case scan.bundle:
		return nil, "", errors.New("this file holds several packs. Unzip it and port them one at a time")
	case scan.manifest == nil && scan.java:
		return nil, "", errors.New("this is already a Java pack. Switch to Java to Bedrock to port it")
	case scan.manifest == nil:
		return nil, "", errors.New("no manifest.json found, so this is not a Bedrock pack")
	}

	files := map[string][]byte{}
	total := 0
	for _, e := range scan.packFiles() {
		content, err := readPackEntry(&e)
		if err != nil {
			return nil, "", fmt.Errorf("could not read %s: %v", e.name, err)
		}
		if total += len(content); total > maxPackTotal {
			return nil, "", errors.New("this pack is too large to port")
		}
		files[scan.rel(e.name)] = content
	}

	desc := ""
	if m := pcReadManifest(scan); m.parsed {
		if header, ok := m.value["header"].(map[string]interface{}); ok {
			desc, _ = header["description"].(string)
			// These point at a language file rather than being the text.
			if strings.HasPrefix(desc, "pack.") {
				desc = ""
			}
		}
	}
	return files, desc, nil
}

func readPackEntry(e *pcEntry) ([]byte, error) {
	rc, err := e.file.Open()
	if err != nil {
		return nil, err
	}
	defer rc.Close()
	data, err := io.ReadAll(io.LimitReader(rc, maxPackFile+1))
	if err == nil && len(data) > maxPackFile {
		err = errors.New("the file is too large")
	}
	return data, err
}

func zipFiles(files map[string][]byte) ([]byte, error) {
	names := make([]string, 0, len(files))
	for name := range files {
		names = append(names, name)
	}
	sort.Strings(names)
	var buf bytes.Buffer
	w := zip.NewWriter(&buf)
	for _, name := range names {
		f, err := w.Create(name)
		if err != nil {
			return nil, err
		}
		if _, err := f.Write(files[name]); err != nil {
			return nil, err
		}
	}
	if err := w.Close(); err != nil {
		return nil, err
	}
	return buf.Bytes(), nil
}
