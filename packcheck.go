package main

import (
	"archive/zip"
	"bytes"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"image/jpeg"
	"image/png"
	"io"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strings"

	"github.com/google/uuid"
)

// Pack Check reads a Bedrock pack and says, in plain words, why it is not
// working, then writes a fixed copy. Nothing here touches the file the user
// handed over: a check only reads, and a fix always writes a new .mcpack.

type PackCheckIssue struct {
	Level   string   `json:"level"`
	Title   string   `json:"title"`
	Detail  string   `json:"detail"`
	Fixable bool     `json:"fixable"`
	FixNote string   `json:"fixNote"`
	Count   int      `json:"count"`
	Paths   []string `json:"paths"`
}

type PackCheckResult struct {
	FileName  string           `json:"fileName"`
	Size      int64            `json:"size"`
	Files     int              `json:"files"`
	Name      string           `json:"name"`
	Version   string           `json:"version"`
	MinEngine string           `json:"minEngine"`
	Icon      string           `json:"icon"`
	Kind      string           `json:"kind"`
	Issues    []PackCheckIssue `json:"issues"`
	Fixable   int              `json:"fixable"`
	Clean     bool             `json:"clean"`
}

type PackFixResult struct {
	OutputPath string           `json:"outputPath"`
	Changes    []string         `json:"changes"`
	Left       []PackCheckIssue `json:"left"`
	Clean      bool             `json:"clean"`
}

// pcEntry is one file in the zip, with its path normalised to forward slashes.
type pcEntry struct {
	name string
	raw  string
	dir  bool
	file *zip.File
}

type pcScan struct {
	size     int64
	entries  []pcEntry
	manifest *pcEntry
	root     string // "" or the extra folder the pack sits in, with a trailing slash
	java     bool
	bundle   bool
	broken   bool
}

var pngSignature = []byte{0x89, 'P', 'N', 'G', '\r', '\n', 0x1a, '\n'}

// CheckBedrockPack reads an uploaded pack (.mcpack / .zip / .mcaddon).
func (a *App) CheckBedrockPack(data []byte, fileName string) (PackCheckResult, error) {
	if len(data) == 0 {
		return PackCheckResult{}, fmt.Errorf("no file data provided")
	}
	return pcAnalyse(data, fileName), nil
}

// CheckInstalledBedrockPack reads a pack from the resource packs folder.
func (a *App) CheckInstalledBedrockPack(packName string) (PackCheckResult, error) {
	data, name, err := a.installedPackBytes(packName)
	if err != nil {
		return PackCheckResult{}, err
	}
	return pcAnalyse(data, name), nil
}

// FixBedrockPack writes a repaired copy of an uploaded pack to the output
// folder and returns what it changed.
func (a *App) FixBedrockPack(data []byte, fileName string) (PackFixResult, error) {
	if len(data) == 0 {
		return PackFixResult{}, fmt.Errorf("no file data provided")
	}
	return a.fixBedrockBytes(data, fileName)
}

// FixInstalledBedrockPack writes a repaired copy of an installed pack to the
// output folder. The installed pack itself is left alone.
func (a *App) FixInstalledBedrockPack(packName string) (PackFixResult, error) {
	data, name, err := a.installedPackBytes(packName)
	if err != nil {
		return PackFixResult{}, err
	}
	return a.fixBedrockBytes(data, name)
}

func (a *App) installedPackBytes(packName string) ([]byte, string, error) {
	if packName == "" || strings.Contains(packName, "..") || strings.ContainsAny(packName, `\/`) {
		return nil, "", fmt.Errorf("invalid pack name")
	}
	target := a.getPackDir(packName)
	st, err := os.Stat(target)
	if err != nil {
		return nil, "", fmt.Errorf("pack not found: %s", packName)
	}
	// The installed packs list also shows loose .mcpack files.
	if !st.IsDir() {
		if !strings.HasSuffix(strings.ToLower(target), ".mcpack") {
			return nil, "", fmt.Errorf("pack not found: %s", packName)
		}
		data, err := os.ReadFile(target)
		if err != nil {
			return nil, "", fmt.Errorf("could not read %s: %v", packName, err)
		}
		return data, packName, nil
	}
	data, err := zipDirToBytes(target)
	if err != nil {
		return nil, "", fmt.Errorf("could not read %s: %v", packName, err)
	}
	return data, packName + ".mcpack", nil
}

// zipDirToBytes packs a folder in memory so an installed pack can be checked
// with the same code as an uploaded .mcpack.
func zipDirToBytes(srcDir string) ([]byte, error) {
	var buf bytes.Buffer
	w := zip.NewWriter(&buf)
	err := filepath.Walk(srcDir, func(p string, info os.FileInfo, err error) error {
		if err != nil {
			return err
		}
		if info.IsDir() {
			return nil
		}
		rel, err := filepath.Rel(srcDir, p)
		if err != nil {
			return err
		}
		f, err := w.Create(filepath.ToSlash(rel))
		if err != nil {
			return err
		}
		file, err := os.Open(p)
		if err != nil {
			return err
		}
		_, copyErr := io.Copy(f, file)
		closeErr := file.Close()
		if copyErr != nil {
			return copyErr
		}
		return closeErr
	})
	if err != nil {
		w.Close()
		return nil, err
	}
	if err := w.Close(); err != nil {
		return nil, err
	}
	return buf.Bytes(), nil
}

func pcScanPack(data []byte) *pcScan {
	s := &pcScan{size: int64(len(data))}
	zr, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil {
		s.broken = true
		return s
	}

	for _, f := range zr.File {
		name := strings.ReplaceAll(f.Name, "\\", "/")
		name = strings.TrimPrefix(name, "./")
		name = strings.TrimLeft(name, "/")
		if name == "" {
			continue
		}
		s.entries = append(s.entries, pcEntry{
			name: name,
			raw:  f.Name,
			dir:  f.FileInfo().IsDir() || strings.HasSuffix(name, "/"),
			file: f,
		})
	}

	// The shallowest manifest.json decides where the pack's top is. A pack
	// zipped as "MyPack/..." is the usual reason it shows nothing.
	best, bestDepth := -1, 1<<30
	manifestDirs := map[string]int{}
	for i := range s.entries {
		e := &s.entries[i]
		if e.dir || isJunkPath(e.name) {
			continue
		}
		if !strings.EqualFold(path.Base(e.name), "manifest.json") {
			continue
		}
		d := strings.Count(e.name, "/")
		manifestDirs[path.Dir(e.name)] = d
		if d < bestDepth {
			best, bestDepth = i, d
		}
	}
	// Several packs side by side at the same level, none at the top: a
	// .mcaddon bundle. A deeper manifest inside one normal pack must not
	// count, or a pack that could be fixed is refused as a bundle.
	shallowest, siblings := 1<<30, 0
	for _, d := range manifestDirs {
		if d < shallowest {
			shallowest = d
		}
	}
	for _, d := range manifestDirs {
		if d == shallowest {
			siblings++
		}
	}
	s.bundle = shallowest > 0 && siblings > 1
	if best >= 0 {
		s.manifest = &s.entries[best]
		s.root = path.Dir(s.manifest.name)
		if s.root == "." || s.root == "/" {
			s.root = ""
		} else {
			s.root += "/"
		}
	}

	hasPackMeta := false
	hasJavaAssets := false
	for _, e := range s.entries {
		lower := strings.ToLower(e.name)
		if path.Base(lower) == "pack.mcmeta" {
			hasPackMeta = true
		}
		if strings.HasPrefix(lower, "assets/minecraft/") || strings.Contains(lower, "/assets/minecraft/") {
			hasJavaAssets = true
		}
	}
	s.java = hasPackMeta || (s.manifest == nil && hasJavaAssets)
	return s
}

func (s *pcScan) rel(name string) string {
	if s.root != "" && strings.HasPrefix(name, s.root) {
		return strings.TrimPrefix(name, s.root)
	}
	return name
}

// packFiles is every real file that belongs to the pack: inside the pack's
// folder and not junk from the zip's operating system.
func (s *pcScan) packFiles() []pcEntry {
	out := make([]pcEntry, 0, len(s.entries))
	for _, e := range s.entries {
		if e.dir || isJunkPath(e.name) {
			continue
		}
		if s.root != "" && !strings.HasPrefix(e.name, s.root) {
			continue
		}
		out = append(out, e)
	}
	return out
}

// iconEntry is the icon the pack would use: the shallowest one that sits
// inside the pack itself (a file outside a wrapper folder is not the pack's).
func (s *pcScan) iconEntry() *pcEntry {
	var best *pcEntry
	bestDepth := 1 << 30
	for _, e := range s.packFiles() {
		base := strings.ToLower(path.Base(e.name))
		if base != "pack_icon.png" && base != "pack_icon.jpg" && base != "pack_icon.jpeg" {
			continue
		}
		d := strings.Count(e.name, "/")
		// At the same depth the exact name wins: a mis-cased copy must never
		// be renamed over the real icon.
		if d < bestDepth || (d == bestDepth && path.Base(e.name) == "pack_icon.png") {
			found := e
			best, bestDepth = &found, d
		}
	}
	return best
}

// What Bedrock makes of the icon. The check turns one of these into a finding
// and the fix acts on the same answer, so the two cannot disagree.
const (
	pcIconOK       = "ok"
	pcIconMissing  = "missing"
	pcIconUnusable = "unusable" // not a PNG and not at the top either
	pcIconNested   = "nested"
	pcIconNotPNG   = "notpng"
	pcIconName     = "name"
)

func pcIconAction(scan *pcScan) (*pcEntry, string) {
	icon := scan.iconEntry()
	if icon == nil {
		return nil, pcIconMissing
	}
	atTop := !strings.Contains(scan.rel(icon.name), "/")
	isPNG := strings.EqualFold(path.Ext(icon.name), ".png")
	switch {
	case !atTop && !isPNG:
		return icon, pcIconUnusable
	case !atTop:
		return icon, pcIconNested
	case !isPNG:
		return icon, pcIconNotPNG
	case path.Base(icon.name) != "pack_icon.png":
		return icon, pcIconName
	}
	return icon, pcIconOK
}

func (s *pcScan) innerPack() string {
	for _, e := range s.entries {
		if e.dir || isJunkPath(e.name) {
			continue
		}
		lower := strings.ToLower(e.name)
		if strings.HasSuffix(lower, ".mcpack") || strings.HasSuffix(lower, ".mcaddon") {
			return e.name
		}
	}
	return ""
}

// pcManifestState is the pack's manifest, read once and used by both the check
// and the fix, so the two cannot disagree about what the file says.
type pcManifestState struct {
	value  map[string]interface{}
	raw    []byte
	parsed bool
	bom    bool
	err    error
}

func pcReadManifest(scan *pcScan) pcManifestState {
	var st pcManifestState
	if scan.manifest == nil {
		return st
	}
	raw, err := pcReadEntry(scan.manifest)
	if err != nil {
		st.err = err
		return st
	}
	st.raw = raw
	trimmed := bytes.TrimPrefix(raw, []byte{0xEF, 0xBB, 0xBF})
	st.bom = len(trimmed) != len(raw)
	if err := json.Unmarshal(trimmed, &st.value); err != nil {
		st.err = err
	} else if st.value == nil {
		st.err = fmt.Errorf("the file is empty")
	} else {
		st.parsed = true
	}
	return st
}

func pcAnalyse(data []byte, fileName string) PackCheckResult {
	scan := pcScanPack(data)
	res := PackCheckResult{
		FileName: fileName,
		Size:     scan.size,
		Kind:     "ok",
		Issues:   []PackCheckIssue{},
		Name:     pcDisplayName(fileName),
	}

	if scan.broken {
		res.Kind = "broken"
		res.Issues = append(res.Issues, PackCheckIssue{
			Level:  "error",
			Title:  "This file is not a pack",
			Detail: "MEW could not open it as a zip. A .mcpack is a zip with a manifest.json inside, so this file is either damaged or it is something else.",
		})
		return res
	}

	files := scan.packFiles()
	res.Files = len(files)

	if scan.java {
		res.Kind = "java"
		res.Issues = append(res.Issues, PackCheckIssue{
			Level:  "error",
			Title:  "This is a Java pack",
			Detail: "It has Java's layout (assets/minecraft or a pack.mcmeta), and Bedrock cannot read that, so the pack never shows up in the list. Port it first, then check the .mcpack that comes out.",
		})
		return res
	}

	if scan.bundle {
		res.Kind = "bundle"
		res.Issues = append(res.Issues, PackCheckIssue{
			Level:  "error",
			Title:  "This holds more than one pack",
			Detail: "It has several packs inside, the way a .mcaddon bundle does. Pack Check looks at one pack at a time, so unzip it and drop the pack you want.",
		})
		return res
	}

	st := pcReadManifest(scan)
	manifest := st.value
	parsed := st.parsed
	hadBOM := st.bom
	manifestErr := st.err

	if parsed {
		if header, ok := manifest["header"].(map[string]interface{}); ok {
			if name, ok := header["name"].(string); ok && strings.TrimSpace(name) != "" {
				res.Name = strings.TrimSpace(name)
			}
			res.Version = versionSliceToText(header["version"])
			res.MinEngine = versionSliceToText(header["min_engine_version"])
		}
	}
	res.Icon = pcIconURI(scan)

	issues := []PackCheckIssue{}
	add := func(level, title, detail string, fixable bool, fixNote string, paths []string, count int) {
		issues = append(issues, PackCheckIssue{
			Level:   level,
			Title:   title,
			Detail:  detail,
			Fixable: fixable,
			FixNote: fixNote,
			Paths:   paths,
			Count:   count,
		})
	}

	// Where the pack starts.
	if scan.manifest == nil {
		add("error", "There is no manifest.json",
			"Every Bedrock pack needs one at the top of the zip. Without it the pack is just a folder of files, and Minecraft ignores it.",
			false, "", nil, 0)
		if inner := scan.innerPack(); inner != "" {
			add("error", "There is another pack inside this one",
				fmt.Sprintf("%q is a pack file, not a folder. Unzip it once and drop the pack that comes out.", inner),
				false, "", nil, 0)
		}
	} else if scan.root != "" {
		rootName := strings.TrimSuffix(scan.root, "/")
		add("error", "The pack is inside another folder",
			fmt.Sprintf("manifest.json sits inside %q, but Bedrock only looks at the top of the zip. This is the usual reason a pack does not appear in the list.", rootName),
			true, fmt.Sprintf("Move everything out of %q so manifest.json is at the top.", rootName),
			pcSample(scan, scan.root, 4), 0)
	}

	if scan.manifest != nil && path.Base(scan.manifest.name) != "manifest.json" {
		add("warn", "manifest.json has the wrong capitalisation",
			fmt.Sprintf("It is named %q. Windows finds it anyway, but phones and tablets read the name exactly, so the pack will not load there.", path.Base(scan.manifest.name)),
			true, "Rename it to manifest.json.", nil, 0)
	}

	// The manifest itself.
	if scan.manifest != nil && manifestErr != nil {
		if hadBOM {
			add("warn", "manifest.json starts with a hidden character",
				"It opens with a BOM, which JSON does not allow. Some editors add it without telling you.",
				true, "Remove the hidden character at the start of manifest.json.", nil, 0)
		}
		add("error", "manifest.json is broken",
			fmt.Sprintf("It is not valid JSON (%v), so Bedrock cannot read the pack's name, UUID or version. A pack with no readable manifest is not a pack.", manifestErr),
			true, "Write a fresh manifest.json that matches the pack, and keep the old one as manifest.json.bak. This replaces what the broken file said and gives the pack a new UUID.",
			nil, 0)
	}

	if parsed {
		if _, ok := manifest["format_version"]; !ok {
			add("error", "manifest.json has no format_version",
				"Bedrock asks for that number before anything else. With none in the file the pack does not load.",
				true, "Add \"format_version\": 2.", nil, 0)
		}

		header, hasHeader := manifest["header"].(map[string]interface{})
		if !hasHeader {
			add("error", "manifest.json has no header",
				"The header holds the pack's name, version and UUID. With no header there is nothing for the pack list to show.",
				true, "Build a header from the pack's file name, with a fresh UUID.", nil, 0)
		} else {
			if name, _ := header["name"].(string); strings.TrimSpace(name) == "" {
				add("warn", "The pack has no name",
					"The pack list shows an empty tile, so the pack is hard to tell apart from the rest.",
					true, fmt.Sprintf("Use %q as the name.", pcDisplayName(fileName)), nil, 0)
			}
			if u, _ := header["uuid"].(string); !pcIsUUID(u) {
				add("error", "The pack has no UUID",
					"Minecraft keeps track of every pack by its UUID. Without a valid one the pack cannot be installed, and two packs that share one replace each other.",
					true, "Write a new UUID into the header.", nil, 0)
			}
			if _, ok := header["min_engine_version"]; !ok {
				add("info", "No min_engine_version",
					"Bedrock falls back to an old default. Most packs still load fine.",
					false, "", nil, 0)
			}
		}

		modules := pcModules(manifest)
		if !pcHasResources(manifest) {
			add("error", "There is no resources module",
				"The modules list is what tells Bedrock this is a texture pack. Without a resources module the pack is ignored.",
				true, "Add a resources module with a fresh UUID.", nil, 0)
		}

		missingUUID := []string{}
		seen := map[string]bool{}
		if header != nil {
			if u, _ := header["uuid"].(string); pcIsUUID(u) {
				seen[strings.ToLower(u)] = true
			}
		}
		repeated := 0
		for _, raw := range modules {
			mod, ok := raw.(map[string]interface{})
			if !ok {
				continue
			}
			modType, _ := mod["type"].(string)
			if modType == "" {
				modType = "module"
			}
			u, _ := mod["uuid"].(string)
			if !pcIsUUID(u) {
				missingUUID = append(missingUUID, modType)
				continue
			}
			lower := strings.ToLower(u)
			if seen[lower] {
				repeated++
				continue
			}
			seen[lower] = true
		}
		if len(missingUUID) > 0 {
			add("warn", "A module has no UUID",
				"Bedrock uses module UUIDs to tell modules apart. A missing one makes the pack unreliable.",
				true, "Write a new UUID into each module that needs one.",
				pcCap(missingUUID, 4), len(missingUUID))
		}
		if repeated > 0 {
			add("warn", "Two UUIDs are the same",
				"Packs and their modules each need their own UUID. Repeated ones make Minecraft treat them as the same thing.",
				true, "Give each repeated UUID a new one.", nil, repeated)
		}

		if missing := pcMissingSubpackFolders(scan, manifest); len(missing) > 0 {
			paths := make([]string, 0, len(missing))
			for _, folder := range missing {
				if folder == "" {
					paths = append(paths, "(no folder name)")
				} else {
					paths = append(paths, "subpacks/"+folder)
				}
			}
			add("warn", "A subpack folder is missing",
				"manifest.json lists a subpack but the pack has no folder for it. Bedrock can refuse to load a pack like that.",
				true, "Remove the subpack entries that point at nothing.",
				pcCap(paths, 4), len(paths))
		}
	}

	// Files.
	junk := []string{}
	for _, e := range scan.entries {
		if isJunkPath(e.name) {
			junk = append(junk, e.name)
		}
	}
	if len(junk) > 0 {
		add("warn", "There are junk files in the pack",
			"Files like .DS_Store, Thumbs.db and the __MACOSX folder come from zipping on a Mac or on Windows. They do nothing, but they make the pack bigger and confuse some tools.",
			true, "Leave them out of the fixed copy.", pcCap(junk, 4), len(junk))
	}

	blockFiles, itemFiles := 0, 0
	var blockPaths, itemPaths []string
	for _, e := range files {
		rel := scan.rel(e.name)
		fixed := pcFixName(rel)
		if fixed == rel {
			continue
		}
		if strings.Contains(strings.ToLower(fixed), "textures/blocks/") {
			blockFiles++
			if len(blockPaths) < 3 {
				blockPaths = append(blockPaths, rel)
			}
		} else {
			itemFiles++
			if len(itemPaths) < 3 {
				itemPaths = append(itemPaths, rel)
			}
		}
	}
	if blockFiles+itemFiles > 0 {
		parts := []string{}
		if blockFiles > 0 {
			parts = append(parts, "textures/block")
		}
		if itemFiles > 0 {
			parts = append(parts, "textures/item")
		}
		add("error", "The textures are in the wrong folder",
			fmt.Sprintf("This pack uses %s. Bedrock reads textures/blocks and textures/items, so none of those textures show.", strings.Join(parts, " and ")),
			true, "Rename them to blocks and items. Nothing else in the pack changes.",
			append(blockPaths, itemPaths...), blockFiles+itemFiles)
	}

	emptyPNG, fakePNG := []string{}, []string{}
	checked := 0
	for _, e := range files {
		if !strings.HasSuffix(strings.ToLower(e.name), ".png") {
			continue
		}
		if checked >= 4000 {
			break
		}
		checked++
		rc, err := e.file.Open()
		if err != nil {
			continue
		}
		head := make([]byte, 8)
		n, _ := io.ReadFull(rc, head)
		rc.Close()
		rel := scan.rel(e.name)
		switch {
		case n == 0:
			emptyPNG = append(emptyPNG, rel)
		case n < 8 || !bytes.Equal(head[:8], pngSignature):
			fakePNG = append(fakePNG, rel)
		}
	}
	if len(emptyPNG) > 0 {
		add("error", "A texture is empty",
			"A 0-byte .png is left behind when a download or a copy fails. Minecraft shows a missing texture for each one.",
			false, "", pcCap(emptyPNG, 4), len(emptyPNG))
	}
	if len(fakePNG) > 0 {
		add("error", "A file says .png but is not a PNG",
			"Some of these hold something else, often an error page saved with the wrong name. Minecraft shows a missing texture for each one.",
			false, "", pcCap(fakePNG, 4), len(fakePNG))
	}

	// The icon: Bedrock only reads pack_icon.png at the top of the pack.
	icon, iconAction := pcIconAction(scan)
	switch iconAction {
	case pcIconMissing:
		add("warn", "There is no pack_icon.png",
			"The pack still works, but the pack list shows a blank square where the picture should be.",
			false, "", nil, 0)
	case pcIconUnusable:
		add("warn", "Bedrock cannot use the icon",
			fmt.Sprintf("It is %q, and Bedrock only reads a pack_icon.png at the top of the pack. The list shows a blank square instead.", scan.rel(icon.name)),
			true, "Convert it to pack_icon.png at the top of the pack.", []string{scan.rel(icon.name)}, 0)
	case pcIconNested:
		add("warn", "The icon is not at the top of the pack",
			fmt.Sprintf("It sits in %q. Bedrock reads pack_icon.png at the top, so this one is ignored and the list shows a blank square.", scan.rel(icon.name)),
			true, "Move it to pack_icon.png at the top of the pack.", []string{scan.rel(icon.name)}, 0)
	case pcIconNotPNG:
		add("warn", "The icon is not a PNG",
			"Bedrock only reads pack_icon.png, so the picture is ignored and the list shows a blank square.",
			true, "Convert it to pack_icon.png at the top of the pack.", nil, 0)
	case pcIconName:
		add("warn", "pack_icon.png has the wrong capitalisation",
			fmt.Sprintf("It is named %q. Windows finds it anyway, but phones and tablets read the name exactly, so the icon goes missing there.", path.Base(icon.name)),
			true, "Rename it to pack_icon.png.", nil, 0)
	default:
		if w, h, err := pcImageSize(icon); err == nil && w > 0 && h > 0 && w != h {
			add("info", "The icon is not square",
				fmt.Sprintf("It is %dx%d, so Bedrock squashes it into a square in the pack list.", w, h),
				false, "", nil, 0)
		}
	}

	// Naming habits that only break on some devices.
	spaced := []string{}
	backslashes := []string{}
	for _, e := range files {
		rel := scan.rel(e.name)
		base := path.Base(rel)
		if strings.Contains(base, " ") || base != strings.ToLower(base) {
			spaced = append(spaced, rel)
		}
	}
	for _, e := range scan.entries {
		if !e.dir && strings.Contains(e.raw, "\\") {
			backslashes = append(backslashes, e.name)
		}
	}
	if len(spaced) > 0 {
		add("info", "Some names have capitals or spaces",
			"Windows does not mind, but phones and tablets read file names exactly, so those textures can go missing there.",
			false, "", pcCap(spaced, 4), len(spaced))
	}
	if len(backslashes) > 0 {
		add("info", "Some paths use backslashes",
			"Zip paths should use forward slashes. Windows opens them anyway, other devices may not.",
			true, "Rewrite them with forward slashes.", pcCap(backslashes, 3), len(backslashes))
	}

	if len(files) > 0 && scan.manifest != nil {
		hasTextures, hasUI := false, false
		for _, e := range files {
			lower := strings.ToLower(scan.rel(e.name))
			// Textures can sit at the top or inside a subpack.
			if strings.Contains(lower, "textures/") {
				hasTextures = true
				break
			}
			if strings.HasPrefix(lower, "ui/") {
				hasUI = true
			}
		}
		if !hasTextures && !hasUI {
			add("info", "There is no textures folder",
				"The pack loads, but it will not change any textures.",
				false, "", nil, 0)
		}
	}

	sort.SliceStable(issues, func(i, j int) bool {
		return pcLevelRank(issues[i].Level) < pcLevelRank(issues[j].Level)
	})
	res.Issues = issues
	res.Clean = true
	for _, it := range issues {
		if it.Fixable {
			res.Fixable++
		}
		if it.Level != "info" {
			res.Clean = false
		}
	}
	return res
}

func (a *App) fixBedrockBytes(data []byte, fileName string) (PackFixResult, error) {
	scan := pcScanPack(data)
	switch {
	case scan.broken:
		return PackFixResult{}, fmt.Errorf("this file is not a pack")
	case scan.java:
		return PackFixResult{}, fmt.Errorf("this is a Java pack. Run it through the Pack Porter first")
	case scan.bundle:
		return PackFixResult{}, fmt.Errorf("this holds more than one pack. Unzip it and fix one of them")
	case scan.manifest == nil:
		return PackFixResult{}, fmt.Errorf("there is no manifest.json to fix")
	}

	changes := []string{}
	structChanges := []string{}

	// Manifest: keep it when it reads, otherwise write a fresh one.
	st := pcReadManifest(scan)
	raw := st.raw
	manifest := st.value
	parsed := st.parsed
	hadBOM := st.bom

	fallback := pcDisplayName(fileName)
	if !parsed {
		manifest = pcNewManifest(fallback)
		changes = append(changes, "Wrote a new manifest.json (the old one is kept as manifest.json.bak).")
	} else if hadBOM {
		changes = append(changes, "Removed the hidden character at the start of manifest.json.")
	}

	if _, ok := manifest["format_version"]; !ok {
		manifest["format_version"] = 2
		changes = append(changes, "Added format_version 2.")
	}

	header, _ := manifest["header"].(map[string]interface{})
	if header == nil {
		header = map[string]interface{}{
			"name":               fallback,
			"description":        "",
			"uuid":               uuid.NewString(),
			"version":            []int{1, 0, 0},
			"min_engine_version": []int{1, 13, 0},
		}
		manifest["header"] = header
		changes = append(changes, "Built a header with the pack's name and version.")
	}
	if name, _ := header["name"].(string); strings.TrimSpace(name) == "" {
		header["name"] = fallback
		changes = append(changes, fmt.Sprintf("Named the pack %q.", fallback))
	}
	if u, _ := header["uuid"].(string); !pcIsUUID(u) {
		header["uuid"] = uuid.NewString()
		changes = append(changes, "Wrote a new header UUID.")
	}

	modules := pcModules(manifest)
	if modules == nil {
		modules = []interface{}{}
	}
	if !pcHasResources(manifest) {
		modules = append(modules, map[string]interface{}{
			"description": "",
			"type":        "resources",
			"uuid":        uuid.NewString(),
			"version":     []int{1, 0, 0},
		})
		manifest["modules"] = modules
		changes = append(changes, "Added a resources module so Bedrock reads it as a texture pack.")
	}

	newModuleUUIDs := 0
	for _, raw := range modules {
		mod, ok := raw.(map[string]interface{})
		if !ok {
			continue
		}
		if u, _ := mod["uuid"].(string); !pcIsUUID(u) {
			mod["uuid"] = uuid.NewString()
			newModuleUUIDs++
		}
	}
	if newModuleUUIDs > 0 {
		changes = append(changes, fmt.Sprintf("Wrote a new UUID into %d module%s.", newModuleUUIDs, pcPlural(newModuleUUIDs)))
	}

	seen := map[string]bool{}
	if u, _ := header["uuid"].(string); pcIsUUID(u) {
		seen[strings.ToLower(u)] = true
	}
	repeated := 0
	for _, raw := range modules {
		mod, ok := raw.(map[string]interface{})
		if !ok {
			continue
		}
		u, _ := mod["uuid"].(string)
		if !pcIsUUID(u) {
			continue
		}
		lower := strings.ToLower(u)
		if seen[lower] {
			mod["uuid"] = uuid.NewString()
			repeated++
			continue
		}
		seen[lower] = true
	}
	if repeated > 0 {
		changes = append(changes, fmt.Sprintf("Gave %d repeated UUID%s a new one.", repeated, pcPlural(repeated)))
	}

	missingSubs := map[string]bool{}
	for _, folder := range pcMissingSubpackFolders(scan, manifest) {
		missingSubs[folder] = true
	}
	if subs, ok := manifest["subpacks"].([]interface{}); ok && len(missingSubs) > 0 {
		keep := make([]interface{}, 0, len(subs))
		removed := 0
		for _, raw := range subs {
			sp, ok := raw.(map[string]interface{})
			if !ok {
				keep = append(keep, raw)
				continue
			}
			folder, _ := sp["folder_name"].(string)
			if missingSubs[strings.ToLower(strings.TrimSpace(folder))] {
				removed++
				continue
			}
			keep = append(keep, sp)
		}
		if removed > 0 {
			if len(keep) == 0 {
				delete(manifest, "subpacks")
			} else {
				manifest["subpacks"] = keep
			}
			changes = append(changes, fmt.Sprintf("Removed %d subpack entr%s that pointed at a missing folder.", removed, pcPluralY(removed)))
		}
	}

	// When the manifest came out of the fix unchanged, its own bytes are copied
	// through, so "copied as it was" stays literally true. Comparing content
	// rather than counting change messages means a repair that forgets to
	// announce itself still cannot leave a stale manifest behind.
	manifestOut := raw
	if !parsed || hadBOM || !pcSameJSON(raw, manifest) {
		var err error
		manifestOut, err = json.MarshalIndent(manifest, "", "    ")
		if err != nil {
			return PackFixResult{}, fmt.Errorf("could not build the manifest: %v", err)
		}
	}

	type outFile struct {
		name string
		data []byte
		src  *zip.File
	}
	outs := []outFile{}
	taken := map[string]bool{}

	droppedJunk, outside, renamed, duplicate, jsonPatched, conflicted := 0, 0, 0, 0, 0, 0
	var jpgIcon *zip.File

	// A file already sitting at the target name wins over one being moved into
	// it: the pack's own copy is the one the game reads today.
	canonical := map[string]bool{}
	for _, e := range scan.packFiles() {
		if rel := scan.rel(e.name); pcFixName(rel) == rel {
			canonical[rel] = true
		}
	}

	// Decide up front whether any texture will move, not as the zip is walked:
	// a .json entry can come before the folder it points at.
	willRename, renameBlock, renameItem := false, false, false
	for _, e := range scan.packFiles() {
		rel := scan.rel(e.name)
		fixed := pcFixName(rel)
		if fixed == rel || canonical[fixed] {
			continue
		}
		willRename = true
		if strings.Contains(strings.ToLower(fixed), "textures/blocks/") {
			renameBlock = true
		} else {
			renameItem = true
		}
	}

	icon, iconAction := pcIconAction(scan)
	iconMoved, iconRenamed := false, false

	for _, e := range scan.entries {
		if e.dir {
			continue
		}
		if isJunkPath(e.name) {
			droppedJunk++
			continue
		}
		if scan.root != "" && !strings.HasPrefix(e.name, scan.root) {
			outside++
			continue
		}

		rel := scan.rel(e.name)
		fixedRel := pcFixName(rel)
		if fixedRel != rel {
			if canonical[fixedRel] {
				conflicted++
				continue
			}
			renamed++
			rel = fixedRel
		}

		base := path.Base(rel)
		isRootManifest := false
		if strings.EqualFold(base, "manifest.json") {
			rel = path.Join(path.Dir(rel), "manifest.json")
			isRootManifest = rel == "manifest.json"
		}
		// Only the icon the check named is moved or converted; every other
		// file keeps the name it already has.
		if icon != nil && e.file == icon.file {
			switch iconAction {
			case pcIconNotPNG, pcIconUnusable:
				jpgIcon = e.file
				continue
			case pcIconNested:
				rel = "pack_icon.png"
				iconMoved = true
			case pcIconName:
				rel = "pack_icon.png"
				iconRenamed = true
			}
		}

		if taken[rel] {
			duplicate++
			continue
		}
		taken[rel] = true
		if isRootManifest {
			outs = append(outs, outFile{name: rel, data: manifestOut})
			continue
		}

		// A renamed texture folder only works if the pack's own .json files
		// point at the new name too.
		if willRename && strings.HasSuffix(strings.ToLower(rel), ".json") && e.file.UncompressedSize64 <= 2<<20 {
			if data, err := pcReadEntry(&e); err == nil {
				if patched := pcPatchJSONPaths(data, renameBlock, renameItem); patched != nil {
					jsonPatched++
					outs = append(outs, outFile{name: rel, data: patched})
					continue
				}
			}
		}
		outs = append(outs, outFile{name: rel, src: e.file})
	}

	if !parsed && len(raw) > 0 && !taken["manifest.json.bak"] {
		taken["manifest.json.bak"] = true
		outs = append(outs, outFile{name: "manifest.json.bak", data: raw})
	}

	if jpgIcon != nil && !taken["pack_icon.png"] {
		if rc, err := jpgIcon.Open(); err == nil {
			img, decodeErr := jpeg.Decode(rc)
			rc.Close()
			if decodeErr == nil {
				var icon bytes.Buffer
				if png.Encode(&icon, img) == nil {
					taken["pack_icon.png"] = true
					outs = append(outs, outFile{name: "pack_icon.png", data: icon.Bytes()})
					changes = append(changes, "Converted pack_icon.jpg to pack_icon.png.")
				}
			}
		}
	}

	if scan.root != "" {
		structChanges = append(structChanges, fmt.Sprintf("Moved the pack out of %q so manifest.json is at the top.", strings.TrimSuffix(scan.root, "/")))
	}
	if droppedJunk > 0 {
		structChanges = append(structChanges, fmt.Sprintf("Left out %d junk file%s (.DS_Store, Thumbs.db, __MACOSX).", droppedJunk, pcPlural(droppedJunk)))
	}
	if outside > 0 {
		structChanges = append(structChanges, fmt.Sprintf("Left out %d file%s that sat outside the pack folder.", outside, pcPlural(outside)))
	}
	if renamed > 0 {
		structChanges = append(structChanges, fmt.Sprintf("Moved %d texture%s into Bedrock's blocks and items folders.", renamed, pcPlural(renamed)))
	}
	if jsonPatched > 0 {
		structChanges = append(structChanges, fmt.Sprintf("Updated the texture paths in %d .json file%s.", jsonPatched, pcPlural(jsonPatched)))
	}
	if conflicted > 0 {
		structChanges = append(structChanges, fmt.Sprintf("Left out %d old file%s that the pack already has in the right folder.", conflicted, pcPlural(conflicted)))
	}
	if iconMoved {
		structChanges = append(structChanges, "Moved the icon to pack_icon.png at the top of the pack.")
	}
	if iconRenamed {
		structChanges = append(structChanges, "Renamed the icon to pack_icon.png.")
	}
	if duplicate > 0 {
		structChanges = append(structChanges, fmt.Sprintf("Kept one copy of %d file name%s that appeared twice.", duplicate, pcPlural(duplicate)))
	}
	backslash := false
	for _, e := range scan.entries {
		if !e.dir && strings.Contains(e.raw, "\\") {
			backslash = true
			break
		}
	}
	if backslash {
		structChanges = append(structChanges, "Wrote every zip path with forward slashes.")
	}
	changes = append(structChanges, changes...)
	if len(changes) == 0 {
		changes = append(changes, "Nothing needed changing, so the pack was copied as it was.")
	}

	if len(outs) == 0 {
		return PackFixResult{}, fmt.Errorf("there is nothing to write into the fixed pack")
	}

	var buf bytes.Buffer
	zw := zip.NewWriter(&buf)
	for _, o := range outs {
		w, err := zw.Create(o.name)
		if err != nil {
			zw.Close()
			return PackFixResult{}, fmt.Errorf("could not build the fixed pack: %v", err)
		}
		if o.data != nil {
			if _, err := w.Write(o.data); err != nil {
				zw.Close()
				return PackFixResult{}, fmt.Errorf("could not build the fixed pack: %v", err)
			}
			continue
		}
		rc, err := o.src.Open()
		if err != nil {
			zw.Close()
			return PackFixResult{}, fmt.Errorf("could not read %s: %v", o.name, err)
		}
		_, copyErr := io.Copy(w, rc)
		rc.Close()
		if copyErr != nil {
			zw.Close()
			return PackFixResult{}, fmt.Errorf("could not copy %s: %v", o.name, copyErr)
		}
	}
	if err := zw.Close(); err != nil {
		return PackFixResult{}, fmt.Errorf("could not build the fixed pack: %v", err)
	}

	outDir := a.getOutputDir()
	if err := os.MkdirAll(outDir, os.ModePerm); err != nil {
		return PackFixResult{}, fmt.Errorf("failed to create output directory: %v", err)
	}
	outPath := filepath.Join(outDir, pcBaseName(fileName)+"-fixed.mcpack")
	if err := writeOutputFile(outPath, buf.Bytes()); err != nil {
		return PackFixResult{}, fmt.Errorf("failed to write the fixed pack: %v", err)
	}

	a.logDebug(fmt.Sprintf("FixBedrockPack: wrote %s (%d change(s))", outPath, len(changes)))

	after := pcAnalyse(buf.Bytes(), filepath.Base(outPath))
	return PackFixResult{
		OutputPath: outPath,
		Changes:    changes,
		Left:       after.Issues,
		Clean:      after.Clean,
	}, nil
}

// pcMissingSubpackFolders lists the subpack folders manifest.json claims but
// the pack does not have. A nameless entry comes back as "".
func pcMissingSubpackFolders(scan *pcScan, manifest map[string]interface{}) []string {
	subs, ok := manifest["subpacks"].([]interface{})
	if !ok || len(subs) == 0 {
		return nil
	}
	have := pcSubpackFolders(scan)
	var missing []string
	for _, raw := range subs {
		sp, ok := raw.(map[string]interface{})
		if !ok {
			continue
		}
		folder, _ := sp["folder_name"].(string)
		key := strings.ToLower(strings.TrimSpace(folder))
		if key == "" || !have[key] {
			missing = append(missing, key)
		}
	}
	return missing
}

// pcSubpackFolders is every folder the pack actually has under subpacks/.
func pcSubpackFolders(scan *pcScan) map[string]bool {
	have := map[string]bool{}
	for _, e := range scan.packFiles() {
		rel := strings.ToLower(scan.rel(e.name))
		if !strings.HasPrefix(rel, "subpacks/") {
			continue
		}
		rest := rel[len("subpacks/"):]
		if i := strings.Index(rest, "/"); i > 0 {
			have[rest[:i]] = true
		}
	}
	return have
}

// pcPatchJSONPaths points the pack's own .json files at the folders the fix
// just renamed: only the folders that really moved are rewritten. It returns
// nil when there is nothing to change.
func pcPatchJSONPaths(data []byte, block, item bool) []byte {
	out := data
	if block {
		out = bytes.ReplaceAll(out, []byte("textures/block/"), []byte("textures/blocks/"))
	}
	if item {
		out = bytes.ReplaceAll(out, []byte("textures/item/"), []byte("textures/items/"))
	}
	if bytes.Equal(out, data) {
		return nil
	}
	return out
}

// pcSameJSON reports whether raw already holds value, ignoring the whitespace
// and byte order it was written with.
func pcSameJSON(raw []byte, value map[string]interface{}) bool {
	var original map[string]interface{}
	if err := json.Unmarshal(bytes.TrimPrefix(raw, []byte{0xEF, 0xBB, 0xBF}), &original); err != nil {
		return false
	}
	a, errA := json.Marshal(original)
	b, errB := json.Marshal(value)
	return errA == nil && errB == nil && bytes.Equal(a, b)
}

// pcReplaceSeg swaps one whole folder segment, keeping the prefix in front of
// it, so subpack textures (subpacks/x/textures/block/...) are covered too.
func pcReplaceSeg(name, from, to string) string {
	lower := strings.ToLower(name)
	i := strings.Index(lower, from)
	if i < 0 || (i > 0 && lower[i-1] != '/') {
		return name
	}
	// Only the last folder in the pattern is renamed. The folders in front of
	// it keep the exact spelling the pack gave them, so nothing else in the
	// path quietly changes case.
	slash := strings.LastIndex(strings.TrimSuffix(from, "/"), "/")
	if slash < 0 {
		return name[:i] + to + name[i+len(from):]
	}
	folderStart := i + slash + 1
	return name[:folderStart] + to[slash+1:] + name[i+len(from):]
}

// pcFixName puts a pack-relative path where Bedrock reads it.
func pcFixName(rel string) string {
	rel = pcReplaceSeg(rel, "textures/block/", "textures/blocks/")
	rel = pcReplaceSeg(rel, "textures/item/", "textures/items/")
	return rel
}

func pcReadEntry(e *pcEntry) ([]byte, error) {
	rc, err := e.file.Open()
	if err != nil {
		return nil, err
	}
	defer rc.Close()
	return io.ReadAll(io.LimitReader(rc, 8<<20))
}

func pcIconURI(s *pcScan) string {
	e := s.iconEntry()
	if e == nil || e.file.UncompressedSize64 > 1<<20 {
		return ""
	}
	data, err := pcReadEntry(e)
	if err != nil || len(data) == 0 {
		return ""
	}
	mime := "image/png"
	if ext := strings.ToLower(path.Ext(e.name)); ext == ".jpg" || ext == ".jpeg" {
		mime = "image/jpeg"
	}
	return "data:" + mime + ";base64," + base64.StdEncoding.EncodeToString(data)
}

func pcImageSize(e *pcEntry) (int, int, error) {
	rc, err := e.file.Open()
	if err != nil {
		return 0, 0, err
	}
	defer rc.Close()
	if strings.EqualFold(path.Ext(e.name), ".png") {
		cfg, err := png.DecodeConfig(rc)
		return cfg.Width, cfg.Height, err
	}
	cfg, err := jpeg.DecodeConfig(rc)
	return cfg.Width, cfg.Height, err
}

func pcSample(scan *pcScan, prefix string, n int) []string {
	var out []string
	for _, e := range scan.entries {
		if e.dir || isJunkPath(e.name) || !strings.HasPrefix(e.name, prefix) {
			continue
		}
		out = append(out, e.name)
		if len(out) >= n {
			return out
		}
	}
	return out
}

func pcCap(list []string, n int) []string {
	if len(list) <= n {
		return list
	}
	return list[:n]
}

func pcModules(m map[string]interface{}) []interface{} {
	if mods, ok := m["modules"].([]interface{}); ok {
		return mods
	}
	return nil
}

func pcHasResources(m map[string]interface{}) bool {
	for _, raw := range pcModules(m) {
		mod, ok := raw.(map[string]interface{})
		if !ok {
			continue
		}
		if t, _ := mod["type"].(string); strings.EqualFold(t, "resources") {
			return true
		}
	}
	return false
}

func pcNewManifest(name string) map[string]interface{} {
	return map[string]interface{}{
		"format_version": 2,
		"header": map[string]interface{}{
			"name":               name,
			"description":        "",
			"uuid":               uuid.NewString(),
			"version":            []int{1, 0, 0},
			"min_engine_version": []int{1, 13, 0},
		},
		"modules": []interface{}{
			map[string]interface{}{
				"description": "",
				"type":        "resources",
				"uuid":        uuid.NewString(),
				"version":     []int{1, 0, 0},
			},
		},
	}
}

func pcIsUUID(s string) bool {
	s = strings.TrimSpace(s)
	if len(s) != 36 {
		return false
	}
	for i, r := range s {
		switch i {
		case 8, 13, 18, 23:
			if r != '-' {
				return false
			}
		default:
			if !((r >= '0' && r <= '9') || (r >= 'a' && r <= 'f') || (r >= 'A' && r <= 'F')) {
				return false
			}
		}
	}
	return true
}

// pcBaseName is the pack name without its file extension.
func pcBaseName(fileName string) string {
	base := path.Base(strings.ReplaceAll(strings.TrimSpace(fileName), "\\", "/"))
	if base == "." || base == "/" {
		base = ""
	}
	lower := strings.ToLower(base)
	for _, ext := range []string{".mcpack", ".mcaddon", ".zip", ".rar"} {
		if strings.HasSuffix(lower, ext) {
			base = base[:len(base)-len(ext)]
			break
		}
	}
	base = strings.TrimSpace(base)
	if base == "" {
		return "pack"
	}
	return base
}

func pcDisplayName(fileName string) string {
	base := pcBaseName(fileName)
	if base == "pack" {
		return "My Pack"
	}
	return base
}

func pcLevelRank(level string) int {
	switch level {
	case "error":
		return 0
	case "warn":
		return 1
	}
	return 2
}

func pcPlural(n int) string {
	if n == 1 {
		return ""
	}
	return "s"
}

func pcPluralY(n int) string {
	if n == 1 {
		return "y"
	}
	return "ies"
}

// isJunkPath is the litter a zip picks up from the machine that made it.
func isJunkPath(name string) bool {
	lower := strings.ToLower(name)
	if strings.HasPrefix(lower, "__macosx/") || strings.Contains(lower, "/__macosx/") {
		return true
	}
	base := path.Base(lower)
	switch base {
	case ".ds_store", "thumbs.db", "desktop.ini":
		return true
	}
	return strings.HasPrefix(base, "._")
}
