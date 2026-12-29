// Package javaport turns the files of a Bedrock resource pack into a Java
// Edition one. It undoes what swim_porter does on the way to Bedrock, and also
// handles the names and formats packs made for Bedrock use.
//
// It builds a Java 1.8 pack first, because Bedrock still uses the texture names
// that release had, and then applies what changed up to the chosen version.
package javaport

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"image"
	"image/color"
	"image/draw"
	_ "image/jpeg"
	"image/png"
	"path"
	"regexp"
	"strings"

	stripjsoncomments "github.com/trapcodeio/go-strip-json-comments"
	"github.com/woozymasta/tga"
	xdraw "golang.org/x/image/draw"
)

// ErrNoTextures means nothing in the pack has a place in a Java pack.
var ErrNoTextures = errors.New("no textures in this pack can be used on Java")

const (
	texRoot = "assets/minecraft/textures/"
	skyRoot = "assets/minecraft/mcpatcher/sky/world0/"
)

// Options describe the pack being written.
type Options struct {
	Version     Version
	Description string
}

// Result is the finished pack: its files by path, and the files that belong in
// a Java pack but could not be read.
type Result struct {
	Files   map[string][]byte
	Skipped []string
}

type converter struct {
	version Version
	maps    map[string]bool   // PBR layers, which are not textures of their own
	in      map[string][]byte // lower-case path inside the pack -> data
	out     map[string][]byte
	skipped []string
}

// Convert builds the Java pack. files is keyed by path from the pack's root.
func Convert(files map[string][]byte, opts Options) (Result, error) {
	c := &converter{version: opts.Version, in: make(map[string][]byte, len(files)), out: map[string][]byte{}}
	for name, data := range files {
		c.in[strings.ToLower(name)] = data
	}

	c.findMaterialMaps()
	c.textures()
	c.grassSide()
	c.sheep()
	c.leather()
	c.leatherItems()
	c.water()
	c.containers()
	c.font()
	c.sky()
	if len(c.out) == 0 {
		return Result{Skipped: c.skipped}, ErrNoTextures
	}
	c.animations()
	c.effects()
	c.modernise()
	c.sounds()

	if img, ok := c.image("pack_icon"); ok {
		c.writePNG("pack.png", img)
	}
	meta, err := opts.Version.packMeta(opts.Description)
	if err != nil {
		return Result{}, err
	}
	c.out["pack.mcmeta"] = meta
	return Result{Files: c.out, Skipped: c.skipped}, nil
}

// Images ----------------------------------------------------------------------

var imageExts = []string{".png", ".tga", ".jpg", ".jpeg"}

func isImage(name string) bool {
	for _, ext := range imageExts {
		if path.Ext(name) == ext {
			return true
		}
	}
	return false
}

func decode(name string, data []byte) (image.Image, error) {
	if path.Ext(name) == ".tga" {
		return tga.Decode(bytes.NewReader(data))
	}
	img, _, err := image.Decode(bytes.NewReader(data))
	return img, err
}

// image reads the texture at base, whichever format the pack has it in.
func (c *converter) image(base string) (image.Image, bool) {
	for _, ext := range imageExts {
		if data, ok := c.in[base+ext]; ok {
			img, err := decode(base+ext, data)
			if err != nil {
				c.skipped = append(c.skipped, base+ext)
				continue
			}
			return img, true
		}
	}
	return nil, false
}

func (c *converter) writePNG(name string, img image.Image) {
	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		c.skipped = append(c.skipped, name)
		return
	}
	c.out[name] = buf.Bytes()
}

// toNRGBA copies img to a plain bitmap whose top left corner is 0,0.
func toNRGBA(img image.Image) *image.NRGBA {
	b := img.Bounds()
	dst := image.NewNRGBA(image.Rect(0, 0, b.Dx(), b.Dy()))
	// Converted pixel by pixel: draw.Draw goes through premultiplied colour,
	// which wipes out the colour of the alpha 1 pixels Bedrock uses as a mask.
	for y := 0; y < b.Dy(); y++ {
		for x := 0; x < b.Dx(); x++ {
			dst.SetNRGBA(x, y, color.NRGBAModel.Convert(img.At(b.Min.X+x, b.Min.Y+y)).(color.NRGBA))
		}
	}
	return dst
}

func mapPixels(img *image.NRGBA, f func(color.NRGBA) color.NRGBA) *image.NRGBA {
	out := image.NewNRGBA(img.Rect)
	for i := 0; i < len(img.Pix); i += 4 {
		p := f(color.NRGBA{R: img.Pix[i], G: img.Pix[i+1], B: img.Pix[i+2], A: img.Pix[i+3]})
		out.Pix[i], out.Pix[i+1], out.Pix[i+2], out.Pix[i+3] = p.R, p.G, p.B, p.A
	}
	return out
}

func tint(p, by color.NRGBA) color.NRGBA {
	mul := func(a, b uint8) uint8 { return uint8(int(a) * int(b) / 255) }
	return color.NRGBA{R: mul(p.R, by.R), G: mul(p.G, by.G), B: mul(p.B, by.B), A: p.A}
}

// Plain textures --------------------------------------------------------------

// renames are the textures that only changed their name, without extension.
var renames = map[string]string{
	"blocks/fire_0":              "blocks/fire_layer_0",
	"blocks/fire_1":              "blocks/fire_layer_1",
	"entity/chest/double_normal": "entity/chest/normal_double",
	"gui/gui":                    "gui/widgets",
	"painting/kz":                "painting/paintings_kristoffer_zetterstrand",
	"models/armor/diamond_1":     "models/armor/diamond_layer_1",
	"models/armor/diamond_2":     "models/armor/diamond_layer_2",
	"models/armor/chain_1":       "models/armor/chainmail_layer_1",
	"models/armor/chain_2":       "models/armor/chainmail_layer_2",
	"models/armor/gold_1":        "models/armor/gold_layer_1",
	"models/armor/gold_2":        "models/armor/gold_layer_2",
	"models/armor/iron_1":        "models/armor/iron_layer_1",
	"models/armor/iron_2":        "models/armor/iron_layer_2",
	"items/compass_atlas":        "items/compass",
	"items/watch_atlas":          "items/clock",
}

// javaBabies are the only young mobs with a texture of their own on Java.
var javaBabies = map[string]bool{
	"entity/happy_ghast/happy_ghast_baby": true,
	"entity/nautilus/nautilus_baby":       true,
}

// handledElsewhere are textures another step writes, because they need more
// than a new name.
var handledElsewhere = map[string]bool{
	"blocks/grass_side":            true,
	"blocks/grass_side_overlay":    true,
	"entity/sheep/sheep":           true,
	"entity/sheep/sheep_fur":       true,
	"models/armor/cloth_1":         true,
	"models/armor/cloth_2":         true,
	"models/armor/leather_1":       true,
	"models/armor/leather_2":       true,
	"models/armor/leather_layer_1": true,
	"models/armor/leather_layer_2": true,
	"blocks/water_still_grey":      true,
	"blocks/water_flow_grey":       true,
	"blocks/grass_side_snow":       true, // drawn as grass_side_snowed on Java
}

var (
	panoramaRe = regexp.MustCompile(`^ui/panorama_[0-5]$`)
	destroyRe  = regexp.MustCompile(`^environment/destroy_stage_[0-9]$`)
	// Folders and sheets that exist only on Bedrock: its own screens, touch
	// controls, Education Edition and mobs with a different model.
	bedrockOnlyRe = regexp.MustCompile(`^(?:ui|uidx|persona_thumbnails|trims|environment/overworld_cubemap|` +
		`gui/(?:newgui|controls)|entity/(?:npc|cushion|spear|horse2|villager2|zombie_villager2|shield_patterns))/|` +
		`^gui/(?:gui2|touchgui2?|spritesheet2?|achievements/(?:hotdog|nub).*)$|` +
		`^items/(?:egg_|map_|bed_|tipped_arrow_|chalkboard_|light_block_|spawn_eggs/)`)
	potionRe = regexp.MustCompile(`^items/potion_bottle_(?:drinkable|splash|empty|lingering)$`)
)

// javaTexture gives the Java path of a texture, both from textures/ and without
// extension. ok is false for what only Bedrock uses.
func (c *converter) javaTexture(base string) (string, bool) {
	if to, ok := renames[base]; ok {
		return to, true
	}
	if to, ok := names.Bedrock[base]; ok {
		return to, true
	}
	if to, ok := names.BedrockModern[base]; ok {
		return to, c.version.since(13, 0)
	}
	switch {
	case handledElsewhere[base]:
		return "", false
	case panoramaRe.MatchString(base):
		return "gui/title/background/" + strings.TrimPrefix(base, "ui/"), true
	case destroyRe.MatchString(base):
		return "blocks/" + strings.TrimPrefix(base, "environment/"), true
	case base == "items/map_empty", base == "items/map_filled":
		return base, true
	case bedrockOnlyRe.MatchString(base),
		c.maps[base],
		strings.HasSuffix(base, "_baby") && !javaBabies[base],
		strings.HasSuffix(base, "_mers"),
		strings.HasSuffix(base, "_carried"),
		strings.HasSuffix(base, "_opaque"),
		strings.HasSuffix(base, "_placeholder"),
		strings.HasSuffix(base, "_mipmap"),
		strings.HasSuffix(base, "_atlas"):
		return "", false
	case strings.HasPrefix(base, "items/potion_bottle_") && !potionRe.MatchString(base):
		// Java tints one bottle; Bedrock has a finished image per potion.
		return "", false
	case strings.HasPrefix(base, "colormap/") && base != "colormap/grass" && base != "colormap/foliage":
		return "../mcpatcher/" + base, true
	}
	return base, true
}

// findMaterialMaps collects the normal, height and metalness layers that
// texture sets point at. Java has no use for them.
func (c *converter) findMaterialMaps() {
	c.maps = map[string]bool{}
	for name, data := range c.in {
		if !strings.HasPrefix(name, "textures/") || !strings.HasSuffix(name, ".texture_set.json") {
			continue
		}
		var file struct {
			Set map[string]any `json:"minecraft:texture_set"`
		}
		if readJSON(data, &file) != nil {
			continue
		}
		dir := path.Dir(strings.TrimPrefix(name, "textures/"))
		for layer, value := range file.Set {
			if to, ok := value.(string); ok && layer != "color" {
				c.maps[path.Join(dir, strings.ToLower(to))] = true
			}
		}
	}
}

// readJSON reads the JSON Bedrock accepts, which may hold comments.
func readJSON(data []byte, into any) error {
	text := strings.TrimPrefix(string(data), "\uFEFF")
	return json.Unmarshal([]byte(stripjsoncomments.Strip(text)), into)
}

func (c *converter) textures() {
	for name, data := range c.in {
		base, isTexture := strings.CutPrefix(name, "textures/")
		if !isTexture {
			continue
		}
		// A pack ported from Java can still carry its animation files.
		if inner, ok := strings.CutSuffix(base, ".png.mcmeta"); ok {
			if to, ok := c.javaTexture(inner); ok {
				c.out[path.Join(texRoot, to)+".png.mcmeta"] = data
			}
			continue
		}
		if !isImage(base) {
			continue
		}
		ext := path.Ext(base)
		stem := strings.TrimSuffix(base, ext)
		to, ok := c.javaTexture(stem)
		if !ok {
			continue
		}
		// A renamed texture never replaces one that already has the Java name.
		if to != stem && c.has("textures/"+to) {
			continue
		}
		if ext != ".png" && c.in["textures/"+stem+".png"] != nil {
			continue
		}
		target := path.Join(texRoot, to) + ".png"
		zombie := stem == "entity/zombie/zombie" || stem == "entity/zombie/husk"
		if ext == ".png" && !zombie {
			c.out[target] = data
			continue
		}
		img, err := decode(name, data)
		if err != nil {
			c.skipped = append(c.skipped, name)
			continue
		}
		pix := toNRGBA(img)
		// Bedrock stores the top half; Java 1.8 wants the square sheet.
		if w := pix.Rect.Dx(); zombie && pix.Rect.Dy()*2 == w {
			full := image.NewNRGBA(image.Rect(0, 0, w, w))
			draw.Draw(full, pix.Rect, pix, image.Point{}, draw.Src)
			pix = full
		}
		c.writePNG(target, pix)
	}
}

func (c *converter) has(base string) bool {
	for _, ext := range imageExts {
		if _, ok := c.in[base+ext]; ok {
			return true
		}
	}
	return false
}

// Textures Bedrock combines ---------------------------------------------------

// maskAlpha is the highest alpha that marks a pixel as masked rather than
// drawn: swim_porter writes 1, Bedrock's own textures use values close to it.
const maskAlpha = 10

// plainsGrass colours the grass strip on the block's side, which the biome
// tint then covers through the overlay.
var plainsGrass = color.NRGBA{R: 0x91, G: 0xBD, B: 0x59, A: 255}

// grassSide splits Bedrock's one masked image into Java's side and overlay.
func (c *converter) grassSide() {
	const base = "textures/blocks/grass_side"
	out := texRoot + "blocks/grass_side"
	overlayData, hasOverlay := c.in[base+"_overlay.png"]
	if hasOverlay {
		c.out[out+"_overlay.png"] = overlayData
	}
	if side, ok := c.in[base+".png"]; ok {
		c.out[out+".png"] = side
		return
	}
	data, ok := c.in[base+".tga"]
	if !ok {
		return
	}
	img, err := decode(base+".tga", data)
	if err != nil {
		c.skipped = append(c.skipped, base+".tga")
		return
	}
	pix := toNRGBA(img)
	if !hasOverlay {
		c.writePNG(out+"_overlay.png", mapPixels(pix, func(p color.NRGBA) color.NRGBA {
			if p.A <= maskAlpha {
				return color.NRGBA{}
			}
			return p
		}))
	}
	c.writePNG(out+".png", mapPixels(pix, func(p color.NRGBA) color.NRGBA {
		if p.A > maskAlpha {
			p = tint(p, plainsGrass)
		}
		p.A = 255
		return p
	}))
}

// sheep splits the stacked body and wool.
func (c *converter) sheep() {
	const base = "textures/entity/sheep/sheep"
	out := texRoot + "entity/sheep/sheep"
	img, ok := c.image(base)
	if !ok {
		return
	}
	pix := toNRGBA(img)
	w, h := pix.Rect.Dx(), pix.Rect.Dy()
	if w != h {
		// Already Java's 2:1 layout, with the wool in its own file.
		c.writePNG(out+".png", pix)
		if fur, ok := c.image(base + "_fur"); ok {
			c.writePNG(out+"_fur.png", fur)
		}
		return
	}
	solid := mapPixels(pix, func(p color.NRGBA) color.NRGBA {
		if p.A > 0 {
			p.A = 255
		}
		return p
	})
	for i, suffix := range []string{"", "_fur"} {
		half := image.NewNRGBA(image.Rect(0, 0, w, h/2))
		draw.Draw(half, half.Rect, solid, image.Point{Y: i * (h / 2)}, draw.Src)
		c.writePNG(out+suffix+".png", half)
	}
}

// leatherItems are masked in the same way as the armour that is worn.
func (c *converter) leatherItems() {
	for _, piece := range []string{"helmet", "chestplate", "leggings", "boots"} {
		base := "items/leather_" + piece
		if c.has("textures/" + base + "_overlay") {
			continue // already in Java's two layers
		}
		if img, ok := c.image("textures/" + base); ok {
			c.splitMask(texRoot+base, toNRGBA(img))
		}
	}
}

// splitMask writes the dyed part of a texture, and as an overlay the masked
// part that keeps its colour.
func (c *converter) splitMask(out string, pix *image.NRGBA) {
	c.writePNG(out+".png", mapPixels(pix, func(p color.NRGBA) color.NRGBA {
		if p.A <= maskAlpha {
			return color.NRGBA{}
		}
		return p
	}))
	c.writePNG(out+"_overlay.png", mapPixels(pix, func(p color.NRGBA) color.NRGBA {
		if p.A == 0 || p.A > maskAlpha {
			return color.NRGBA{}
		}
		p.A = 255
		return p
	}))
}

// leather splits the masked leather armour into Java's dyed layer and overlay.
func (c *converter) leather() {
	for i := 1; i <= 2; i++ {
		out := fmt.Sprintf("%smodels/armor/leather_layer_%d", texRoot, i)
		if img, ok := c.image(fmt.Sprintf("textures/models/armor/leather_%d", i)); ok {
			c.splitMask(out, toNRGBA(img))
			continue
		}
		// Bedrock's cloth texture is already brown and Java dyes it again, so
		// only its brightness is kept.
		if img, ok := c.image(fmt.Sprintf("textures/models/armor/cloth_%d", i)); ok {
			c.writePNG(out+".png", mapPixels(toNRGBA(img), func(p color.NRGBA) color.NRGBA {
				v := max(p.R, p.G, p.B)
				return color.NRGBA{R: v, G: v, B: v, A: p.A}
			}))
		}
	}
}

var waterBlue = color.NRGBA{R: 0x3F, G: 0x76, B: 0xE4, A: 255}

// water colours Bedrock's grey water, which Java 1.8 draws untinted.
func (c *converter) water() {
	for _, kind := range []string{"still", "flow"} {
		base := "textures/blocks/water_" + kind
		out := texRoot + "blocks/water_" + kind + ".png"
		if c.version.since(13, 0) {
			// The biome colours water now, so it has to be grey.
			if img, ok := c.image(base + "_grey"); ok {
				c.writePNG(out, img)
			} else if img, ok := c.image(base); ok {
				c.writePNG(out, mapPixels(toNRGBA(img), greyWater))
			}
			continue
		}
		if c.has(base) {
			continue
		}
		if img, ok := c.image(base + "_grey"); ok {
			c.writePNG(out, mapPixels(toNRGBA(img), func(p color.NRGBA) color.NRGBA {
				p = tint(p, waterBlue)
				p.A = uint8(min(int(p.A), 180))
				return p
			}))
		}
	}
}

// effects takes the potion effect icons, single files on Java since 1.14.
func (c *converter) effects() {
	if !c.version.since(14, 0) {
		return
	}
	for name := range c.in {
		base, ok := strings.CutPrefix(name, "textures/ui/")
		if !ok || !isImage(base) {
			continue
		}
		effect, ok := strings.CutSuffix(strings.TrimSuffix(base, path.Ext(base)), "_effect")
		if !ok || strings.Contains(effect, "/") {
			continue
		}
		if effect == "village_hero" {
			effect = "hero_of_the_village"
		}
		if img, ok := c.image(strings.TrimSuffix(name, path.Ext(name))); ok {
			c.writePNG(texRoot+"mob_effect/"+effect+".png", img)
		}
	}
}

// containers uses the copy of the Java screens some ported packs keep in an
// assets folder, for packs that have nothing in textures/gui/container.
func (c *converter) containers() {
	const from = "assets/minecraft/textures/gui/container/"
	for name := range c.in {
		if strings.HasPrefix(name, "textures/gui/container/") {
			return
		}
	}
	for name, data := range c.in {
		if strings.HasPrefix(name, from) && path.Ext(name) == ".png" {
			c.out[name] = data
		}
	}
}

func (c *converter) font() {
	for name, data := range c.in {
		base, ok := strings.CutPrefix(name, "font/")
		if !ok || strings.Contains(base, "/") {
			continue
		}
		switch {
		case base == "default8.png":
			c.out[texRoot+"font/ascii.png"] = data
		case strings.HasPrefix(base, "unicode_page_") && path.Ext(base) == ".png",
			base == "ascii_sga.png":
			c.out[texRoot+"font/"+base] = data
		}
	}
}

func (c *converter) sounds() {
	for name, data := range c.in {
		if strings.HasPrefix(name, "sounds/") && path.Ext(name) == ".ogg" {
			c.out["assets/minecraft/"+name] = data
		}
	}
}

// Sky -------------------------------------------------------------------------

// skyProperties keeps one sky up all day. OptiFine wants fade times that cover
// 24 hours, so the only gap is the minute around midnight.
const skyProperties = `source=./cloud1.png
startFadeIn=0:00
endFadeIn=0:01
startFadeOut=23:59
endFadeOut=0:00
blend=alpha
rotate=false
`

const cubemapDir = "textures/environment/overworld_cubemap/cubemap_"

// skyBase finds the sky: the pack's own, or else its first subpack's.
func (c *converter) skyBase() (string, bool) {
	if c.has(cubemapDir + "0") {
		return cubemapDir, true
	}
	best := ""
	for name := range c.in {
		i := strings.Index(name, "/"+cubemapDir+"0.")
		if i < 0 || !strings.HasPrefix(name, "subpacks/") || !isImage(name) {
			continue
		}
		if base := name[:i+1] + cubemapDir; best == "" || base < best {
			best = base
		}
	}
	return best, best != ""
}

// sky lays the six cubemap faces out on the 3 by 2 sheet OptiFine and MCPatcher
// read. The positions are the reverse of swim_porter's cubemap.BuildCubemap.
func (c *converter) sky() {
	base, ok := c.skyBase()
	if !ok {
		return
	}
	var faces [6]*image.NRGBA
	size := 0
	for i := range faces {
		img, ok := c.image(fmt.Sprintf("%s%d", base, i))
		if !ok {
			// A sheet with a hole in it would show as a black wall.
			c.skipped = append(c.skipped, fmt.Sprintf("%s%d", base, i))
			return
		}
		faces[i] = toNRGBA(img)
		size = max(size, faces[i].Rect.Dx(), faces[i].Rect.Dy())
	}
	cells := [6]image.Point{{2, 0}, {0, 1}, {1, 1}, {2, 1}, {1, 0}, {0, 0}}
	sheet := image.NewNRGBA(image.Rect(0, 0, size*3, size*2))
	for i, face := range faces {
		if i >= 4 { // top and bottom are turned around
			face = rotate180(face)
		}
		at := cells[i].Mul(size)
		cell := image.Rectangle{Min: at, Max: at.Add(image.Pt(size, size))}
		if face.Rect.Dx() == size && face.Rect.Dy() == size {
			draw.Draw(sheet, cell, face, image.Point{}, draw.Src)
		} else {
			xdraw.CatmullRom.Scale(sheet, cell, face, face.Rect, xdraw.Src, nil)
		}
	}
	c.writePNG(skyRoot+"cloud1.png", sheet)
	c.out[skyRoot+"sky1.properties"] = []byte(skyProperties)
}

func rotate180(img *image.NRGBA) *image.NRGBA {
	out := image.NewNRGBA(img.Rect)
	n := len(img.Pix)
	for i := 0; i < n; i += 4 {
		copy(out.Pix[n-4-i:n-i], img.Pix[i:i+4])
	}
	return out
}

// Animations ------------------------------------------------------------------

// frameTimes are the speeds Java gives its own animated blocks, in ticks.
var frameTimes = map[string]int{
	"blocks/water_still":      2,
	"blocks/lava_still":       2,
	"blocks/lava_flow":        3,
	"blocks/sea_lantern":      5,
	"blocks/prismarine_rough": 300,
}

type flipbook struct {
	Texture string          `json:"flipbook_texture"`
	Ticks   int             `json:"ticks_per_frame"`
	Frames  json.RawMessage `json:"frames"`
}

// animations writes the .mcmeta a strip of frames needs. Without one Java
// refuses the texture and shows the purple and black checker.
func (c *converter) animations() {
	books := map[string]flipbook{}
	if raw, ok := c.in["textures/flipbook_textures.json"]; ok {
		var list []flipbook
		if readJSON(raw, &list) == nil {
			for _, b := range list {
				from := strings.TrimPrefix(strings.ToLower(b.Texture), "textures/")
				from = strings.TrimSuffix(from, "_grey")
				if to, ok := c.javaTexture(from); ok {
					books[to] = b
				}
			}
		}
	}

	for name, data := range c.out {
		base := strings.TrimPrefix(name, texRoot)
		if !strings.HasPrefix(base, "blocks/") && !strings.HasPrefix(base, "items/") {
			continue
		}
		if path.Ext(base) != ".png" {
			continue
		}
		if _, ok := c.out[name+".mcmeta"]; ok {
			continue
		}
		cfg, _, err := image.DecodeConfig(bytes.NewReader(data))
		if err != nil || cfg.Width == 0 || cfg.Height <= cfg.Width || cfg.Height%cfg.Width != 0 {
			continue
		}
		stem := strings.TrimSuffix(base, ".png")
		animation := map[string]any{}
		if t := frameTimes[stem]; t > 0 {
			animation["frametime"] = t
		}
		if b, ok := books[stem]; ok {
			if b.Ticks > 0 {
				animation["frametime"] = b.Ticks
			}
			// Bedrock also allows a plain count here, which Java does not.
			var frames []int
			if json.Unmarshal(b.Frames, &frames) == nil && validFrames(frames, cfg.Height/cfg.Width) {
				animation["frames"] = frames
			}
		}
		meta, err := json.Marshal(map[string]any{"animation": animation})
		if err == nil {
			c.out[name+".mcmeta"] = meta
		}
	}
}

func validFrames(frames []int, count int) bool {
	for _, f := range frames {
		if f < 0 || f >= count {
			return false
		}
	}
	return len(frames) > 0
}
