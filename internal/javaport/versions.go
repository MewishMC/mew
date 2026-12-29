package javaport

import (
	"bytes"
	_ "embed"
	"encoding/json"
	"fmt"
	"image"
	"image/color"
	"image/draw"
	"path"
	"strings"
)

// Version is a Java release a pack can be written for.
type Version struct {
	ID     string `json:"id"`
	Label  string `json:"label"`
	format int
	num    int // 1.21.4 is 2104, so releases compare as numbers
}

// Versions are the releases on offer, each standing for a range that reads the
// same pack layout.
var Versions = []Version{
	{ID: "1.8.9", Label: "1.8.9", format: 1, num: 809},
	{ID: "1.12.2", Label: "1.11 to 1.12.2", format: 3, num: 1202},
	{ID: "1.16.5", Label: "1.16.2 to 1.16.5", format: 6, num: 1605},
	{ID: "1.20.1", Label: "1.20 and 1.20.1", format: 15, num: 2001},
	{ID: "1.21.1", Label: "1.21 and 1.21.1", format: 34, num: 2101},
	{ID: "1.21.4", Label: "1.21.4", format: 46, num: 2104},
	{ID: "1.21.11", Label: "1.21.11", format: 75, num: 2111},
}

// FindVersion looks a release up by its ID.
func FindVersion(id string) (Version, bool) {
	for _, v := range Versions {
		if v.ID == id {
			return v, true
		}
	}
	return Version{}, false
}

// since reports whether the release has what came with minor.patch.
func (v Version) since(minor, patch int) bool { return v.num >= minor*100+patch }

func (v Version) packMeta(description string) ([]byte, error) {
	pack := map[string]any{"pack_format": v.format, "description": description}
	if v.since(21, 9) {
		pack["min_format"], pack["max_format"] = v.format, v.format
	}
	return json.MarshalIndent(map[string]any{"pack": pack}, "", "  ")
}

// names.json holds the texture names and sheet positions that changed between
// releases. It was worked out by comparing the official textures of each one.
//
//go:embed names.json
var namesJSON []byte

// region is a rectangle on a sheet that is Width pixels wide at its base size.
type region struct {
	Sheet             string
	X, Y, W, H, Width int
}

func (r *region) UnmarshalJSON(data []byte) error {
	return json.Unmarshal(data, &[]any{&r.Sheet, &r.X, &r.Y, &r.W, &r.H, &r.Width})
}

var names struct {
	Bedrock       map[string]string            `json:"bedrock"`       // Bedrock's own names -> Java 1.12
	BedrockModern map[string]string            `json:"bedrockModern"` // the same for what came after 1.12
	Renames       map[string]map[string]string `json:"renames"`
	Paintings     map[string]region            `json:"paintings"`
	Particles     map[string]region            `json:"particles"`
	Sprites       map[string]region            `json:"sprites"`
}

func init() {
	if err := json.Unmarshal(namesJSON, &names); err != nil {
		panic("javaport: names.json: " + err.Error())
	}
}

// modernise takes the finished 1.8 pack through each change up to the release.
func (c *converter) modernise() {
	v := c.version
	if v.since(9, 0) {
		c.dials()
		c.redstone()
		c.rename("1.9")
	}
	if v.since(12, 0) {
		c.beds()
	}
	if !v.since(13, 0) {
		return
	}
	c.rename("1.13")
	if v.since(14, 0) {
		c.cut(names.Paintings)
		c.cut(names.Particles)
		c.rename("1.14")
	}
	if v.since(15, 0) {
		c.chests()
		c.rename("1.15")
	}
	if v.since(17, 0) {
		c.rename("1.17")
	}
	if v.since(19, 3) {
		c.rename("1.19.3")
	}
	if v.since(20, 0) {
		c.glint()
	}
	if v.since(20, 2) {
		c.cut(names.Sprites)
		c.scaleWidgets()
	}
	if v.since(21, 2) {
		c.arrow()
		c.rename("1.21.2")
	}
	if v.since(21, 5) {
		c.springMobs()
		c.moon()
		c.rename("1.21.5")
	}

	// The default look beats one with its parts in the wrong places.
	for name, from := range remodelled {
		if v.since(from[0], from[1]) {
			delete(c.out, texRoot+name+".png")
		}
	}

	for name, data := range c.out {
		for from, to := range map[string]string{"blocks/": "block/", "items/": "item/"} {
			if rest, ok := strings.CutPrefix(name, texRoot+from); ok {
				delete(c.out, name)
				c.out[texRoot+to+rest] = data
			}
		}
		// OptiFine dropped the MCPatcher folder in 1.13.
		if rest, ok := strings.CutPrefix(name, "assets/minecraft/mcpatcher/"); ok {
			delete(c.out, name)
			c.out["assets/minecraft/optifine/"+rest] = data
		}
	}
}

func (c *converter) rename(step string) {
	// Collected first: one texture's old name can be another's new one.
	moved := map[string][]byte{}
	for from, to := range names.Renames[step] {
		for _, ext := range []string{".png", ".png.mcmeta"} {
			if data, ok := c.out[texRoot+from+ext]; ok {
				delete(c.out, texRoot+from+ext)
				moved[path.Join(texRoot, to)+ext] = data
			}
		}
	}
	for name, data := range moved {
		// What the pack already has under the new name is the better match.
		if c.out[name] == nil {
			c.out[name] = data
		}
	}
}

// sheet reads a texture this conversion already wrote.
func (c *converter) sheet(name string) (*image.NRGBA, bool) {
	data, ok := c.out[texRoot+name+".png"]
	if !ok {
		return nil, false
	}
	img, _, err := image.Decode(bytes.NewReader(data))
	if err != nil {
		c.skipped = append(c.skipped, name)
		return nil, false
	}
	return toNRGBA(img), true
}

func cropNRGBA(src *image.NRGBA, r image.Rectangle) *image.NRGBA {
	dst := image.NewNRGBA(image.Rect(0, 0, r.Dx(), r.Dy()))
	draw.Draw(dst, dst.Rect, src, r.Min, draw.Src)
	return dst
}

func blank(img *image.NRGBA) bool {
	for i := 3; i < len(img.Pix); i += 4 {
		if img.Pix[i] != 0 {
			return false
		}
	}
	return true
}

// cut replaces sheets with the separate files newer releases use. Sheets that
// are still read whole, such as the inventory background, stay.
func (c *converter) cut(regions map[string]region) {
	sheets := map[string]*image.NRGBA{}
	for to, r := range regions {
		img, seen := sheets[r.Sheet]
		if !seen {
			img, _ = c.sheet(r.Sheet)
			sheets[r.Sheet] = img
		}
		if img == nil {
			continue
		}
		scale := func(n int) int { return n * img.Rect.Dx() / r.Width }
		rect := image.Rect(scale(r.X), scale(r.Y), scale(r.X+r.W), scale(r.Y+r.H))
		if rect.Empty() || !rect.In(img.Rect) {
			continue
		}
		part := cropNRGBA(img, rect)
		// An empty spot is one the pack never drew, not an invisible sprite. The
		// crosshair and the like would vanish in game.
		if blank(part) {
			continue
		}
		c.writePNG(texRoot+to+".png", part)
	}
	for name := range sheets {
		if !strings.HasPrefix(name, "gui/container/") && name != "gui/recipe_book" {
			delete(c.out, texRoot+name+".png")
		}
	}
}

// scaleWidgets keeps the edges of buttons and sliders from being stretched.
func (c *converter) scaleWidgets() {
	for _, name := range []string{"button", "button_disabled", "button_highlighted", "slider"} {
		file := texRoot + "gui/sprites/widget/" + name + ".png"
		if _, ok := c.out[file]; ok {
			c.out[file+".mcmeta"] = []byte(`{"gui":{"scaling":{"type":"nine_slice","width":200,"height":20,"border":3}}}`)
		}
	}
}

// dials splits the compass and clock strips into a file per frame.
func (c *converter) dials() {
	for name, count := range map[string]int{"items/compass": 32, "items/clock": 64} {
		img, ok := c.sheet(name)
		if !ok {
			continue
		}
		delete(c.out, texRoot+name+".png")
		delete(c.out, texRoot+name+".png.mcmeta")
		w := img.Rect.Dx()
		if img.Rect.Dy() != w*count {
			continue
		}
		for i := 0; i < count; i++ {
			frame := cropNRGBA(img, image.Rect(0, i*w, w, (i+1)*w))
			c.writePNG(fmt.Sprintf("%s%s_%02d.png", texRoot, name, i), frame)
		}
	}
}

// glint gives items and armour a copy each of the enchantment shine they shared.
func (c *converter) glint() {
	const old = texRoot + "misc/enchanted_item_glint.png"
	data, ok := c.out[old]
	if !ok {
		return
	}
	delete(c.out, old)
	c.out[texRoot+"misc/enchanted_glint_item.png"] = data
	c.out[texRoot+"misc/enchanted_glint_entity.png"] = data
}

// redstone redraws the dust from its two 1.8 textures. Java 1.9 has a line for
// each direction and a dot instead of a cross.
func (c *converter) redstone() {
	const dust = "blocks/redstone_dust_"
	if line, ok := c.sheet(dust + "line"); ok {
		upright := image.NewNRGBA(image.Rect(0, 0, line.Rect.Dy(), line.Rect.Dx()))
		for y := 0; y < line.Rect.Dy(); y++ {
			for x := 0; x < line.Rect.Dx(); x++ {
				upright.SetNRGBA(y, x, line.NRGBAAt(x, y))
			}
		}
		c.writePNG(texRoot+dust+"line0.png", upright)
		c.writePNG(texRoot+dust+"line1.png", upright)
		// Shading made for the default dust would show on top of this one.
		c.writePNG(texRoot+dust+"overlay.png", image.NewNRGBA(line.Rect))
	}
	if cross, ok := c.sheet(dust + "cross"); ok {
		w, h := cross.Rect.Dx(), cross.Rect.Dy()
		dot := image.NewNRGBA(cross.Rect)
		middle := image.Rect(w*5/16, h*5/16, w*11/16, h*11/16)
		draw.Draw(dot, middle, cross, middle.Min, draw.Src)
		c.writePNG(texRoot+dust+"dot.png", dot)
	}
	for _, part := range []string{"line", "cross", "line_overlay", "cross_overlay"} {
		delete(c.out, texRoot+dust+part+".png")
	}
}

// box is a cuboid on an entity texture, unfolded the way Minecraft does it.
type box struct{ w, h, d, v int }

// The lid, the base and the lock of a chest. A double chest is 15 wide per half.
func chestBoxes(w int) []box {
	lock := 2
	if w == 15 {
		lock = 1
	}
	return []box{{w, 5, 14, 0}, {w, 10, 14, 19}, {lock, 4, 1, 0}}
}

// chests turns the chest over, which is how it has been drawn since 1.15, and
// splits double chests into their halves.
func (c *converter) chests() {
	for _, kind := range []string{"normal", "trapped", "christmas", "ender"} {
		base := "entity/chest/" + kind
		if img, ok := c.sheet(base); ok && img.Rect.Dx() == img.Rect.Dy() {
			c.writePNG(texRoot+base+".png", turnChest(img, 14, 1, 0))
		}
		if img, ok := c.sheet(base + "_double"); ok {
			delete(c.out, texRoot+base+"_double.png")
			if img.Rect.Dx() == img.Rect.Dy()*2 {
				c.writePNG(texRoot+base+"_left.png", turnChest(img, 15, 2, 1))
				c.writePNG(texRoot+base+"_right.png", turnChest(img, 15, 2, 0))
			}
		}
	}
}

// turnChest draws one chest, or half of one, from an old sheet that has it
// parts times as wide.
func turnChest(old *image.NRGBA, width, parts, part int) *image.NRGBA {
	s := old.Rect.Dy() / 64
	out := image.NewNRGBA(image.Rect(0, 0, 64*s, 64*s))
	for _, b := range chestBoxes(width) {
		full := b.w * parts
		off := b.w * part
		other := b.w * (parts - 1 - part)
		type move struct {
			to, from image.Point
			w, h     int
			mirror   bool // turned half round instead of flipped upside down
		}
		moves := []move{
			{image.Pt(b.d, b.v), image.Pt(b.d+full+off, b.v), b.w, b.d, false},
			{image.Pt(b.d+b.w, b.v), image.Pt(b.d+off, b.v), b.w, b.d, false},
			{image.Pt(b.d, b.v+b.d), image.Pt(2*b.d+full+other, b.v+b.d), b.w, b.h, true},
			{image.Pt(2*b.d+b.w, b.v+b.d), image.Pt(b.d+off, b.v+b.d), b.w, b.h, true},
		}
		if part == 0 { // the outer sides; the halves' inner ones are never seen
			moves = append(moves, move{image.Pt(0, b.v+b.d), image.Pt(0, b.v+b.d), b.d, b.h, true})
		}
		if part == parts-1 {
			moves = append(moves, move{image.Pt(b.d+b.w, b.v+b.d), image.Pt(b.d+full, b.v+b.d), b.d, b.h, true})
		}
		for _, m := range moves {
			for y := 0; y < m.h*s; y++ {
				for x := 0; x < m.w*s; x++ {
					sx := x
					if m.mirror {
						sx = m.w*s - 1 - x
					}
					p := old.NRGBAAt(m.from.X*s+sx, m.from.Y*s+m.h*s-1-y)
					out.SetNRGBA(m.to.X*s+x, m.to.Y*s+y, p)
				}
			}
		}
	}
	return out
}

// springMobs handles the farm animals 1.21.5 redrew. The pig only got a taller
// sheet. The cow's parts moved, so an old one is left out, see remodelled.
func (c *converter) springMobs() {
	if img, ok := c.sheet("entity/pig/pig"); ok {
		delete(c.out, texRoot+"entity/pig/pig.png")
		w := img.Rect.Dx()
		full := image.NewNRGBA(image.Rect(0, 0, w, w))
		draw.Draw(full, img.Rect, img, image.Point{}, draw.Src)
		c.writePNG(texRoot+"entity/pig/temperate_pig.png", full)
	}
}

// remodelled mobs and screens, and the release each texture stops fitting from.
var remodelled = map[string][2]int{
	"gui/container/villager":                     {14, 0},
	"gui/title/minecraft":                        {20, 0},
	"entity/dolphin":                             {13, 0},
	"entity/fox/fox":                             {14, 0},
	"entity/zombie_villager/zombie_villager":     {14, 0},
	"entity/wolf/wolf_armor":                     {20, 5},
	"entity/equipment/wolf_body/armadillo_scute": {21, 2},
	"entity/slime/magmacube":                     {21, 2},
	"entity/cow/cow":                             {21, 5},
	"entity/cow/temperate_cow":                   {21, 5},
	"entity/cow/red_mooshroom":                   {21, 5},
	"entity/cow/brown_mooshroom":                 {21, 5},
}

// arrow gives the shaft and the feathers the second side they have had since
// 1.21.2, which is the first one mirrored.
func (c *converter) arrow() {
	const name = "entity/projectiles/arrow"
	img, ok := c.sheet(name)
	if !ok || img.Rect.Dx() < 32 {
		return
	}
	s := img.Rect.Dx() / 32
	for y := 0; y < 5*s; y++ {
		for x := 0; x < 16*s; x++ {
			img.SetNRGBA(32*s-1-x, y, img.NRGBAAt(x, y))
		}
	}
	feathers := image.Rect(0, 5*s, 5*s, 10*s)
	draw.Draw(img, feathers.Add(image.Pt(5*s, 0)), img, feathers.Min, draw.Src)
	c.writePNG(texRoot+name+".png", img)
}

// beds cuts Bedrock's one long bed into the head and foot halves of Java's.
func (c *converter) beds() {
	for name := range c.out {
		base, ok := strings.CutPrefix(name, texRoot+"entity/bed/")
		if !ok || !strings.HasSuffix(base, ".png") {
			continue
		}
		img, ok := c.sheet("entity/bed/" + strings.TrimSuffix(base, ".png"))
		if !ok || img.Rect.Dx() != img.Rect.Dy() || img.Rect.Dx() < 64 {
			continue
		}
		s := img.Rect.Dx() / 64
		at := func(x, y, w, h int) image.Rectangle { return image.Rect(x*s, y*s, (x+w)*s, (y+h)*s) }
		// Java keeps the legs on the right. With something there it is a Java bed.
		if !blank(cropNRGBA(img, at(50, 0, 12, 24))) {
			continue
		}
		out := image.NewNRGBA(img.Rect)
		move := func(from image.Rectangle, x, y int) {
			to := image.Pt(x*s, y*s)
			draw.Draw(out, image.Rectangle{Min: to, Max: to.Add(from.Size())}, img, from.Min, draw.Src)
		}
		move(at(0, 0, 22, 6), 0, 0)
		move(at(0, 6, 44, 16), 0, 6)
		move(at(22, 0, 16, 6), 22, 22)
		move(at(0, 22, 44, 16), 0, 28)
		for i := 0; i < 4; i++ {
			move(at(i%2*12, 38+i/2*6, 12, 6), 50, i*6)
		}
		c.writePNG(name, out)
	}
}

func (c *converter) moon() {
	img, ok := c.sheet("environment/moon_phases")
	if !ok {
		return
	}
	delete(c.out, texRoot+"environment/moon_phases.png")
	w, h := img.Rect.Dx()/4, img.Rect.Dy()/2
	for i, phase := range []string{
		"full_moon", "waning_gibbous", "third_quarter", "waning_crescent",
		"new_moon", "waxing_crescent", "first_quarter", "waxing_gibbous",
	} {
		at := image.Pt(i%4*w, i/4*h)
		c.writePNG(texRoot+"environment/celestial/moon/"+phase+".png",
			cropNRGBA(img, image.Rectangle{Min: at, Max: at.Add(image.Pt(w, h))}))
	}
}

// greyWater undoes the blue of older packs: since 1.13 the biome colours it.
func greyWater(p color.NRGBA) color.NRGBA {
	v := max(p.R, p.G, p.B)
	return color.NRGBA{R: v, G: v, B: v, A: p.A}
}
