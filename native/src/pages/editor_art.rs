//! One open texture: its layers, selection and undo history. Nothing here draws or saves.
use super::editor_px::*;
use std::{ops::Range, sync::Arc};

pub type Mask = Arc<Vec<bool>>;
pub type Point = [f64; 2];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Join {
    Replace,
    Add,
    Subtract,
}

/// Everything undo restores. Copies share unchanged rows and masks, so a step costs only what it changed.
#[derive(Clone, PartialEq)]
pub struct State {
    pub active: u32,
    pub sel: Option<Mask>,
    pub layers: Vec<Layer>,
}

pub struct Art {
    pub now: State,
    // shortcut: unlimited history, as in the Vue editor; cap it if long sessions on huge textures use too much memory
    pub undo: Vec<State>,
    pub redo: Vec<State>,
    next_id: u32,
    /// What is on screen and what a save writes.
    pub comp: Img,
    /// What the file holds.
    pub saved: Img,
    /// The active layer as it was before the Adjust Color preview.
    before: Option<Img>,
    /// Rows of `comp` that changed since the owner last took them.
    pub changed: Range<usize>,
    /// Counts selections, so the owner knows when to redraw its outline.
    pub sel_no: u64,
}

impl Art {
    pub fn new(img: Img) -> Self {
        let now = State { active: 1, sel: None, layers: vec![Layer::new(1, "Layer 1", img.clone())] };
        Self { undo: vec![now.clone()], redo: vec![], next_id: 2, comp: img.clone(), saved: img, before: None, changed: 0..0, sel_no: 0, now }
    }

    pub fn w(&self) -> usize {
        self.comp.w
    }

    pub fn h(&self) -> usize {
        self.comp.h()
    }

    pub fn dirty(&self) -> bool {
        self.before.is_none() && self.comp != self.saved
    }

    pub fn index(&self) -> usize {
        self.now.layers.iter().position(|l| l.id == self.now.active).unwrap_or(0)
    }

    pub fn layer(&mut self) -> &mut Layer {
        let i = self.index();
        &mut self.now.layers[i]
    }

    fn id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id - 1
    }

    /// Remembers the state before an edit.
    pub fn commit(&mut self) {
        self.redo.clear();
        if self.undo.last() != Some(&self.now) {
            self.undo.push(self.now.clone());
        }
    }

    pub fn refresh(&mut self) {
        let first = &self.now.layers[0].img;
        if (first.w, first.h()) != (self.w(), self.h()) {
            self.comp = Img::blank(first.w, first.h());
            self.changed = 0..first.h();
        }
        let rows = composite(&mut self.comp, &self.now.layers);
        if !rows.is_empty() {
            self.changed = if self.changed.is_empty() { rows } else { self.changed.start.min(rows.start)..self.changed.end.max(rows.end) };
        }
    }

    pub fn undo(&mut self) {
        if let Some(s) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.now, s));
            self.restored();
        }
    }

    pub fn redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.now, s));
            self.restored();
        }
    }

    fn restored(&mut self) {
        self.sel_no += 1;
        self.refresh();
    }

    /// Changes the active layer's pixels inside the selection, without an undo step of its own.
    pub fn paint(&mut self, f: impl FnOnce(&mut Img, Option<&[bool]>)) {
        let sel = self.now.sel.clone();
        f(&mut self.layer().img, sel.as_ref().map(|m| &m[..]));
        self.refresh();
    }

    pub fn edit(&mut self, f: impl FnOnce(&mut Img, Option<&[bool]>)) {
        self.commit();
        self.paint(f);
    }

    pub fn bucket(&mut self, [x, y]: Point, tolerance: u32, color: Px) {
        self.edit(|img, sel| {
            let mut mask = similar(img, x.floor(), y.floor(), tolerance, false);
            if let Some(sel) = sel {
                mask.iter_mut().zip(sel).for_each(|(m, s)| *m &= s);
            }
            fill(img, &mask, color);
        });
    }

    pub fn mark_centre(&mut self) {
        let (x, y) = (self.w() / 2, self.h() / 2);
        self.edit(|img, _| img.row_mut(y)[x] = [0, 0, 0, 255]);
    }

    pub fn erase_selected(&mut self) {
        self.edit(|img, sel| match sel {
            Some(m) => img.clear(m, true),
            None => *img = Img::blank(img.w, img.h()),
        });
    }

    /// The active layer's selected pixels, on a canvas of the same size.
    pub fn copied(&mut self) -> Img {
        let mut img = self.layer().img.clone();
        if let Some(m) = &self.now.sel {
            img.clear(m, false);
        }
        img
    }

    // ---- selection

    pub fn select(&mut self, sel: Option<Vec<bool>>) {
        self.now.sel = sel.map(Arc::new);
        self.sel_no += 1;
    }

    pub fn select_all(&mut self) {
        self.commit();
        self.select(Some(vec![true; self.w() * self.h()]));
    }

    pub fn deselect(&mut self) {
        if self.now.sel.is_some() {
            self.commit();
            self.select(None);
        }
    }

    pub fn wand(&mut self, [x, y]: Point, tolerance: u32, join: Join, global: bool) {
        let mask = similar(&self.layer().img, x.floor(), y.floor(), tolerance, global);
        self.commit();
        self.select(Some(joined(self.now.sel.as_ref(), mask, join)));
    }

    /// Selects the pixels a drag from `a` to `b` touches; `base` is the selection from before the drag.
    pub fn select_rect(&mut self, base: Option<&Mask>, a: Point, b: Point, join: Join) {
        let side = |i: usize, max: usize| {
            let lo = a[i].min(b[i]).floor().clamp(0.0, max as f64) as usize;
            let hi = a[i].max(b[i]).ceil().clamp(0.0, max as f64) as usize;
            lo..if hi == lo { (lo + 1).min(max) } else { hi }
        };
        let (w, xs) = (self.w(), side(0, self.w()));
        let mut mask = vec![false; w * self.h()];
        for y in side(1, self.h()) {
            mask[y * w..][xs.clone()].fill(true);
        }
        self.select(Some(joined(base, mask, join)));
    }

    // ---- Adjust Color

    pub fn preview(&mut self, adjust: &Adjust) {
        let base = self.before.take().unwrap_or_else(|| self.layer().img.clone());
        self.layer().img = base.clone();
        if adjust.active() {
            self.before = Some(base);
            self.paint(|img, sel| adjust.apply(img, sel));
        } else {
            self.refresh();
        }
    }

    pub fn cancel_preview(&mut self) {
        if let Some(img) = self.before.take() {
            self.layer().img = img;
            self.refresh();
        }
    }

    pub fn adjust(&mut self, adjust: &Adjust) {
        self.cancel_preview();
        if adjust.active() {
            self.edit(|img, sel| adjust.apply(img, sel));
        }
    }

    // ---- layers

    fn add(&mut self, at: usize, layer: Layer) {
        self.now.active = layer.id;
        self.now.layers.insert(at, layer);
        self.refresh();
    }

    pub fn add_layer(&mut self, name: Option<&str>, img: Option<Img>) {
        self.commit();
        let n = self.now.layers.len();
        let name = name.map_or_else(|| format!("Layer {}", n + 1), str::to_owned);
        let img = img.unwrap_or_default().on_canvas(self.w(), self.h());
        let layer = Layer::new(self.id(), name, img);
        self.add(n, layer);
    }

    pub fn duplicate_layer(&mut self) {
        self.commit();
        let (at, id) = (self.index() + 1, self.id());
        let l = self.layer().clone();
        self.add(at, Layer { id, name: format!("{} copy", l.name), visible: true, ..l });
    }

    pub fn delete_layer(&mut self) {
        if self.now.layers.len() > 1 {
            self.commit();
            let i = self.index();
            self.now.layers.remove(i);
            self.now.active = self.now.layers[i.min(self.now.layers.len() - 1)].id;
            self.refresh();
        }
    }

    pub fn move_layer(&mut self, up: bool) {
        let i = self.index();
        let to = if up { i + 1 } else { i.wrapping_sub(1) };
        if to < self.now.layers.len() {
            self.commit();
            self.now.layers.swap(i, to);
            self.refresh();
        }
    }

    pub fn merge_down(&mut self) {
        let i = self.index();
        if i > 0 {
            self.commit();
            let mut img = Img::blank(self.w(), self.h());
            composite(&mut img, &self.now.layers[i - 1..=i]);
            self.now.layers.remove(i);
            let below = &mut self.now.layers[i - 1];
            (below.img, below.opacity, below.blend) = (img, 100, Blend::Normal);
            self.now.active = below.id;
            self.refresh();
        }
    }

    pub fn flatten(&mut self) {
        if self.now.layers.len() > 1 {
            self.commit();
            let id = self.id();
            self.now.layers = vec![Layer::new(id, "Flattened", self.comp.clone())];
            self.now.active = id;
            self.refresh();
        }
    }

    // ---- size

    fn each_layer(&mut self, f: impl Fn(&Img) -> Img) {
        self.commit();
        self.now.layers.iter_mut().for_each(|l| l.img = f(&l.img));
        self.select(None);
        self.refresh();
    }

    pub fn resize(&mut self, w: usize, h: usize) {
        if (w, h) != (self.w(), self.h()) {
            self.each_layer(|img| img.resized(w, h));
        }
    }

    /// Makes room for a pasted picture. The layers keep their size where they fit and are scaled where they do not.
    pub fn resize_canvas(&mut self, w: usize, h: usize) {
        if (w, h) != (self.w(), self.h()) {
            self.each_layer(|img| if img.w > w || img.h() > h { img.resized(w, h) } else { img.on_canvas(w, h) });
        }
    }
}

fn joined(base: Option<&Mask>, mut mask: Vec<bool>, join: Join) -> Vec<bool> {
    let Some(base) = base else { return mask };
    mask.iter_mut().zip(base.iter()).for_each(|(m, b)| match join {
        Join::Replace => {}
        Join::Add => *m |= b,
        Join::Subtract => *m = *b && !*m,
    });
    mask
}

/// The border of a selection as straight lines, neighbouring pixel edges merged. Each is [x0, y0, x1, y1].
pub fn outline(mask: &[bool], w: usize) -> Vec<[u32; 4]> {
    let h = mask.len() / w;
    let on = |x: usize, y: usize| x < w && y < h && mask[y * w + x];
    let mut lines = vec![];
    // Every line between two rows (or columns), where one side is selected and the other is not.
    let mut trace = |lanes: usize, len: usize, edge: &dyn Fn(usize, usize) -> bool, line: &dyn Fn(u32, u32, u32) -> [u32; 4]| {
        for lane in 0..=lanes {
            let mut start = None;
            for i in 0..=len {
                match (i < len && edge(lane, i), start) {
                    (true, None) => start = Some(i),
                    (false, Some(s)) => {
                        lines.push(line(lane as u32, s as u32, i as u32));
                        start = None;
                    }
                    _ => {}
                }
            }
        }
    };
    trace(h, w, &|y, x| on(x, y) != on(x, y.wrapping_sub(1)), &|y, a, b| [a, y, b, y]);
    trace(w, h, &|x, y| on(x, y) != on(x.wrapping_sub(1), y), &|x, a, b| [x, a, x, b]);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Px = [255, 0, 0, 255];
    const BLUE: Px = [0, 0, 255, 255];

    fn art(w: usize, h: usize) -> Art {
        Art::new(Img::from_rgba(w, &RED.repeat(w * h)))
    }

    fn dab(a: &mut Art, x: f64, y: f64) {
        a.edit(|img, m| stamp(img, m, [x, y], 1, Dab::Paint(BLUE)));
    }

    #[test]
    fn undo_and_redo_walk_through_every_state() {
        let mut a = art(4, 4);
        let start = a.comp.clone();
        dab(&mut a, 1.0, 1.0);
        assert_eq!(a.changed, 1..2);
        let one = a.comp.clone();
        dab(&mut a, 2.0, 3.0);
        assert!(a.dirty() && a.changed == (1..4));
        a.undo();
        assert!(a.comp == one);
        a.undo();
        assert!(a.comp == start && !a.dirty());
        a.redo();
        assert!(a.comp == one);
        dab(&mut a, 0.0, 0.0);
        assert!(a.redo.is_empty());
        a.redo();
        assert_eq!(a.comp.row(0)[0], BLUE);
    }

    #[test]
    fn a_selection_limits_edits() {
        let mut a = art(4, 2);
        a.select_rect(None, [1.2, 0.3], [1.9, 0.4], Join::Replace);
        let base = a.now.sel.clone();
        a.select_rect(base.as_ref(), [3.0, 1.0], [3.0, 9.0], Join::Add);
        a.bucket([1.0, 0.0], 0, BLUE);
        assert_eq!((a.comp.row(0), a.comp.row(1)), (&[RED, BLUE, RED, RED][..], &[RED, RED, RED, BLUE][..]));
        a.erase_selected();
        assert_eq!((a.comp.row(0)[1], a.comp.row(1)[3]), ([0; 4], [0; 4]));
        let base = a.now.sel.clone();
        a.select_rect(base.as_ref(), [0.0, 0.0], [4.0, 1.0], Join::Subtract);
        assert_eq!(a.now.sel.as_ref().unwrap().iter().filter(|m| **m).count(), 1);
        assert_eq!(a.copied().row(0), [[0; 4]; 4]);
    }

    #[test]
    fn a_preview_is_never_taken_for_an_edit() {
        let mut a = art(2, 2);
        let adjust = Adjust { hue: 120, ..Default::default() };
        a.preview(&adjust);
        assert!(a.comp.row(0)[0] == [0, 255, 0, 255] && !a.dirty());
        a.preview(&Adjust { hue: 240, ..Default::default() });
        assert_eq!(a.comp.row(0)[0], BLUE);
        a.cancel_preview();
        assert!(a.comp == a.saved);
        a.adjust(&adjust);
        assert!(a.dirty() && a.comp.row(0)[0] == [0, 255, 0, 255]);
        a.undo();
        assert!(a.comp == a.saved);
    }

    #[test]
    fn layers_come_back_with_undo() {
        let mut a = art(2, 1);
        a.add_layer(None, None);
        assert_eq!((a.now.layers.len(), &*a.layer().name), (2, "Layer 2"));
        dab(&mut a, 0.0, 0.0);
        a.layer().opacity = 0;
        a.refresh();
        assert!(!a.dirty());
        a.layer().opacity = 100;
        a.merge_down();
        assert_eq!((a.now.layers.len(), a.comp.row(0)), (1, &[BLUE, RED][..]));
        a.undo();
        assert_eq!(a.now.layers.len(), 2);
        a.move_layer(false);
        assert_eq!(a.comp.row(0), [RED, RED]);
        a.duplicate_layer();
        assert_eq!(a.layer().name, "Layer 2 copy");
        a.flatten();
        a.resize(4, 2);
        assert_eq!((a.w(), a.h(), a.changed.clone()), (4, 2, 0..2));
        while !a.undo.is_empty() {
            a.undo();
        }
        assert!(a.comp == a.saved && a.now.layers.len() == 1);
    }

    #[test]
    fn outlines_merge_neighbouring_edges() {
        let mut lines = outline(&[true, true, false, true, true, false], 3);
        lines.sort();
        assert_eq!(lines, [[0, 0, 0, 2], [0, 0, 2, 0], [0, 2, 2, 2], [2, 0, 2, 2]]);
    }
}
