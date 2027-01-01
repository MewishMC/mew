//! Places a tree of controls: sizes, anchors, offsets, stacks, grids and scroll views.
use super::jsonui_tree::{Node, pair};
use serde_json::Value;

/// A placed control. The list keeps document order, parents first.
pub struct Placed<'a> {
    pub node: &'a Node,
    pub rect: [f64; 4],
    pub parent: Option<usize>,
    pub layer: i64,
    /// Opacity handed down by parents that pass it on.
    pub alpha: f64,
    pub clip: Option<[f64; 4]>,
}

type Known = [Option<f64>; 2];

/// The unloaded game font is stood in for by fixed 6 by 9 characters, as in the web version.
pub const CHAR: [f64; 2] = [6.0, 9.0];

pub fn font_scale(node: &Node) -> f64 {
    let size = match node.text("font_size") {
        Some("small") => 0.5,
        Some("large") => 2.0,
        Some("extra_large") => 4.0,
        _ => 1.0,
    };
    size * node.number("font_scale_factor").unwrap_or(1.0)
}

/// The widths of a label's lines before wrapping.
pub fn lines(node: &Node) -> Vec<f64> {
    let scale = font_scale(node);
    let text = node.text("text").unwrap_or_default();
    text.split('\n').filter(|l| !l.is_empty()).map(|l| l.chars().count() as f64 * CHAR[0] * scale).collect()
}

/// How many rows a line of this width takes; a row holds whole characters only.
pub fn wrapped(width: f64, room: f64, scale: f64) -> f64 {
    let row = (room / (CHAR[0] * scale) + 0.0001).floor() * CHAR[0] * scale;
    if row > 0.0 { (width / row - 0.0001).ceil().max(1.0) } else { 1.0 }
}

struct Around<'a> {
    siblings: &'a [Node],
    me: usize,
    /// What is left in a stack for each child that fills.
    fill: Known,
    /// The cell size a grid gives children without a size of their own.
    cell: Known,
}

const ALONE: Around = Around { siblings: &[], me: 0, fill: [None, None], cell: [None, None] };

fn vertical(node: &Node) -> bool {
    node.text("orientation") != Some("horizontal")
}

/// A size as terms, for example `100%c + 4px`.
fn terms(spec: &str) -> Vec<(f64, &str)> {
    let mut out = vec![];
    let mut rest = spec.trim();
    let mut sign = 1.0;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix(['+', '-']) {
            sign = if rest.starts_with('-') { -1.0 } else { 1.0 };
            rest = r.trim_start();
            continue;
        }
        let end = rest.find(['+', '-']).unwrap_or(rest.len());
        let term = rest[..end].trim();
        let digits = term.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(term.len());
        out.push((sign * term[..digits].parse().unwrap_or(1.0), term[digits..].trim()));
        rest = &rest[end..];
    }
    out
}

fn axis_of<'a>(node: &'a Node, key: &str, axis: usize) -> Option<&'a Value> {
    node.props.get(key)?.as_array()?.get(axis)
}

fn length(node: &Node, spec: &Value, axis: usize, parent: Known, own: Known, around: &Around) -> Option<f64> {
    if let Some(n) = spec.as_f64() {
        return Some(n);
    }
    let spec = spec.as_str()?;
    if spec == "fill" {
        return around.fill[axis];
    }
    let mut sum = 0.0;
    for (n, unit) in terms(spec) {
        sum += match unit {
            "" | "px" => n,
            "%" => n / 100.0 * parent[axis]?,
            "%c" => n / 100.0 * content(node, axis, own, false),
            "%cm" => n / 100.0 * content(node, axis, own, true),
            "%x" => n / 100.0 * own[0]?,
            "%y" => n / 100.0 * own[1]?,
            "%sm" => {
                let others = around.siblings.iter().enumerate().filter(|(i, s)| *i != around.me && s.visible.get() && !depends(s, axis, "%sm"));
                // One that fills what is left has no size yet, so it does not count.
                let known = |s: &Node| match size(s, parent, &ALONE) {
                    [Some(w), Some(h)] => Some([w, h][axis]),
                    _ => None,
                };
                n / 100.0 * others.filter_map(|(_, s)| known(s)).fold(0.0, f64::max)
            }
            "default" => natural(node, axis, around.cell[axis].or(parent[axis]), own)?,
            _ => return None,
        };
    }
    Some(sum)
}

fn depends(node: &Node, axis: usize, unit: &str) -> bool {
    axis_of(node, "size", axis).and_then(Value::as_str).is_some_and(|s| s.contains(unit))
}

fn natural(node: &Node, axis: usize, parent: Option<f64>, own: Known) -> Option<f64> {
    match node.kind.as_str() {
        "label" => {
            let (lines, scale) = (lines(node), font_scale(node));
            let widest = lines.iter().copied().fold(0.0, f64::max);
            Some(if axis == 0 {
                widest
            } else {
                let room = own[0].unwrap_or(widest);
                lines.iter().map(|w| wrapped(*w, room, scale)).sum::<f64>() * CHAR[1] * scale
            })
        }
        "stack_panel" if (axis == 1) == vertical(node) => Some(content(node, axis, own, false)),
        "grid" => {
            let cells = content(node, axis, own, false);
            if cells > 0.0 || node.props.contains_key("grid_item_template") { Some(cells) } else { parent }
        }
        "scrollbar_box" if axis == 1 => {
            let share = node.thumb.get();
            Some(if share < 1.0 { (parent? * share).ceil() } else { parent? })
        },
        _ => parent,
    }
}

/// What each filling child of a stack gets along its direction, once the stack's own size is known.
fn left_over(node: &Node, own: Known) -> Known {
    let mut fill: Known = [Some(0.0), Some(0.0)];
    if node.kind != "stack_panel" {
        return fill;
    }
    let main = if vertical(node) { 1 } else { 0 };
    let shown = || node.children.iter().enumerate().filter(|(_, c)| c.visible.get());
    let fills = shown().filter(|(_, c)| depends(c, main, "fill")).count();
    fill[main] = match own[main] {
        Some(room) if fills > 0 => {
            let taken: f64 = shown().filter_map(|(me, c)| size(c, own, &Around { siblings: &node.children, me, ..ALONE })[main]).sum();
            Some(((room - taken) / fills as f64).max(0.0))
        }
        _ => None,
    };
    fill
}

/// The room a control's visible children take along one axis: their sum, or the largest.
fn content(node: &Node, axis: usize, own: Known, largest: bool) -> f64 {
    if node.kind == "label" {
        return natural(node, axis, None, own).unwrap_or(0.0);
    }
    if node.kind == "grid" {
        let cells: Vec<Known> = node.children.iter().map(|c| size(c, own, &ALONE)).collect();
        let largest = |axis: usize| cells.iter().filter_map(|c| c[axis]).fold(0.0, f64::max);
        let cell = largest(axis);
        let count = match pair(node.props.get("grid_dimensions")) {
            Some(d) => d[axis],
            None if axis == 1 && rows_wrap(node) => own[0].map_or(1.0, |room| (cells.len() as f64 / columns(room, largest(0))).ceil()),
            None if axis == 0 => cells.len() as f64,
            None => 1.0,
        };
        return cell * count;
    }
    let fill = left_over(node, own);
    let sizes = node.children.iter().enumerate().filter(|(_, c)| c.visible.get()).map(|(me, c)| {
        size(c, own, &Around { siblings: &node.children, me, fill, ..ALONE })[axis].unwrap_or(0.0)
    });
    if largest { sizes.fold(0.0, f64::max) } else { sizes.sum() }
}

/// A control's size; an axis stays None while it hangs on a parent that is not known yet.
fn size(node: &Node, parent: Known, around: &Around) -> Known {
    let default = Value::from("default");
    let spec = |axis| axis_of(node, "size", axis).unwrap_or(&default);
    let mut own: Known = [None, None];
    // The width of a picture inside can hang on this control's height, so that comes first where it can.
    let limited = ["max_size", "min_size"].iter().any(|k| axis_of(node, k, 0).and_then(Value::as_str).is_some_and(|s| s.contains("%y")));
    let first = if limited || depends(node, 0, "%y") || (depends(node, 0, "%c") && !depends(node, 1, "%x") && !depends(node, 1, "%c")) { 1 } else { 0 };
    for axis in [first, 1 - first] {
        let mut value = length(node, spec(axis), axis, parent, own, around);
        for (key, pick) in [("max_size", f64::min as fn(f64, f64) -> f64), ("min_size", f64::max)] {
            let limit = axis_of(node, key, axis).filter(|s| *s != "default" && *s != "fill").and_then(|s| length(node, s, axis, parent, own, around));
            value = value.map(|v| limit.map_or(v, |l| pick(v, l)));
        }
        if let (1, Some(cell)) = (axis, &node.cell) {
            value = Some(value.unwrap_or(0.0).max(size(cell, own, &ALONE)[1].unwrap_or(0.0)));
        }
        own[axis] = value;
        // A dragged and resized control keeps its share of the parent in these two values.
        let share = ["#size_binding_x", "#size_binding_y"][axis];
        if let Some(share) = node.props.get("property_bag").and_then(|b| b[share].as_f64()) {
            own[axis] = parent[axis].map(|p| p * share);
        }
        let widest = ["inherit_max_sibling_width", "inherit_max_sibling_height"][axis];
        if node.props.get(widest) == Some(&Value::Bool(true)) && !(0..2).any(|a| depends(node, a, "fill")) {
            let others = length(node, &"100%sm".into(), axis, parent, own, around).unwrap_or(0.0);
            own[axis] = Some(own[axis].unwrap_or(0.0).max(others));
        }
    }
    own
}

fn anchor(name: Option<&str>) -> [f64; 2] {
    let name = name.unwrap_or("center");
    let part = |low: &str, high: &str| if name.contains(low) { 0.0 } else if name.contains(high) { 1.0 } else { 0.5 };
    [part("left", "right"), part("top", "bottom")]
}

fn offset(node: &Node, room: [f64; 2], own: [f64; 2]) -> [f64; 2] {
    [0, 1].map(|axis| {
        axis_of(node, "offset", axis).filter(|s| *s != "default").and_then(|s| length(node, s, axis, room.map(Some), own.map(Some), &ALONE)).unwrap_or(0.0)
    })
}

pub fn place(root: &Node, room: [f64; 2]) -> Vec<Placed<'_>> {
    loop {
        let placed = pass(root, room);
        // A hidden scroll bar gives its room back, so everything is placed again.
        if !scroll(&placed) {
            return placed;
        }
    }
}

/// Hides what does not fit by priority and the bars of scroll views whose content fits, and sizes the other bars. True when something changed.
fn scroll(placed: &[Placed]) -> bool {
    let mut views: Vec<Option<usize>> = vec![];
    for (i, p) in placed.iter().enumerate() {
        let above = p.parent.and_then(|p| views[p]);
        views.push(if p.node.kind == "scroll_view" { Some(i) } else { above });
    }
    let mut changed = false;
    for (i, stack) in placed.iter().enumerate().filter(|(_, p)| p.node.props.get("use_priority") == Some(&Value::Bool(true))) {
        changed |= crowd_out(stack, placed.iter().filter(|p| p.parent == Some(i)));
    }
    for (i, view) in placed.iter().enumerate().filter(|(_, p)| p.node.kind == "scroll_view") {
        let inside = |want: &dyn Fn(&Node) -> bool| placed[i + 1..].iter().zip(&views[i + 1..]).find(|(p, v)| **v == Some(i) && want(p.node)).map(|f| f.0);
        let named = |key: &str| view.node.text(key).and_then(|name| inside(&|n| n.name == name));
        let (Some(content), Some(port), Some(bar)) = (named("scroll_content"), named("scroll_view_port"), named("scroll_box_and_track_panel")) else { continue };
        if !bar.node.visible.get() {
            continue;
        }
        let share = port.rect[3] / content.rect[3].max(0.001);
        if share >= 1.0 {
            bar.node.visible.set(false);
            changed = true;
        } else if let Some(thumb) = inside(&|n| n.kind == "scrollbar_box") {
            changed |= (thumb.node.thumb.replace(share) - share).abs() > 0.0001;
        }
    }
    changed
}

/// Hides the less important children of a stack that is too small for all of them. True when something changed.
fn crowd_out<'a>(stack: &Placed, children: impl Iterator<Item = &'a Placed<'a>>) -> bool {
    let main = if vertical(stack.node) { 3 } else { 2 };
    let mut levels = std::collections::BTreeMap::<i64, Vec<&Placed>>::new();
    for c in children.filter(|c| c.node.visible.get()) {
        levels.entry(c.node.number("priority").unwrap_or(0.0) as i64).or_default().push(c);
    }
    let (mut used, mut full, mut changed) = (0.0, false, false);
    for (level, group) in levels {
        used += group.iter().map(|c| c.rect[main]).sum::<f64>();
        full |= used > stack.rect[main] + 0.001;
        if full && level > 0 {
            group.iter().for_each(|c| c.node.visible.set(false));
            changed = true;
        }
    }
    changed
}

fn pass(root: &Node, room: [f64; 2]) -> Vec<Placed<'_>> {
    let mut out = vec![];
    // A screen fills the window unless it asks for another size, and then it sits in the middle.
    let own = match root.props.get("size") {
        Some(_) => size(root, room.map(Some), &ALONE).map(|s| s.unwrap_or(0.0)),
        None => room,
    };
    let top = Placed { node: root, rect: [(room[0] - own[0]) / 2.0, (room[1] - own[1]) / 2.0, own[0], own[1]], parent: None, layer: root.number("layer").unwrap_or(0.0) as i64, alpha: 1.0, clip: None };
    push(top, &mut out);
    out
}

fn push<'a>(placed: Placed<'a>, out: &mut Vec<Placed<'a>>) {
    let (node, [x, y, w, h]) = (placed.node, placed.rect);
    let (layer, alpha, me) = (placed.layer, placed.alpha, out.len());
    let flag = |key: &str| node.props.get(key) == Some(&Value::Bool(true));
    let alpha = if flag("propagate_alpha") { alpha * node.number("alpha").unwrap_or(1.0) } else { alpha };
    let clip = if flag("clips_children") {
        let c = placed.clip.unwrap_or(placed.rect);
        let low = [c[0].max(x), c[1].max(y)];
        Some([low[0], low[1], ((c[0] + c[2]).min(x + w) - low[0]).max(0.0), ((c[1] + c[3]).min(y + h) - low[1]).max(0.0)])
    } else {
        placed.clip
    };
    out.push(placed);
    let room = [Some(w), Some(h)];
    let dims = pair(node.props.get("grid_dimensions")).filter(|_| node.kind == "grid");
    let cell = dims.map_or([None, None], |d| [Some(w / d[0].max(1.0)), Some(h / d[1].max(1.0))]);
    let stack = node.kind == "stack_panel";
    let main = if vertical(node) { 1 } else { 0 };
    let around = |me, fill| Around { siblings: &node.children, me, fill, cell };
    let fill = left_over(node, room);
    let mut along = 0.0;
    for (i, child) in node.children.iter().enumerate() {
        let own = size(child, room, &around(i, fill)).map(|s| s.unwrap_or(0.0));
        let shift = offset(child, [w, h], own);
        let (from, to) = (anchor(child.text("anchor_from")), anchor(child.text("anchor_to")));
        let mut at = [0, 1].map(|a| [w, h][a] * from[a] - own[a] * to[a] + shift[a]);
        if stack {
            at[main] = along;
            if node.props.get("use_child_anchors") != Some(&Value::Bool(true)) {
                at[1 - main] = 0.0;
            }
            if child.visible.get() {
                along += own[main];
            }
        } else if node.kind == "grid" {
            at = grid_place(node, child, [w, h], own);
        } else if let Some(area) = dropdown_area(node, child).and_then(|name| above(out, me, name)) {
            // An open list stays inside the area it names, over its button if it has to. One too tall for it is centred.
            let (top, spare) = (area[1] - y, area[3] - own[1]);
            at[1] = if spare < 0.0 { top + spare / 2.0 } else { at[1].clamp(top, top + spare) };
        } else if child.kind == "scrollbar_box" {
            at[1] = 0.0;
        } else if child.kind == "slider_box" {
            at[0] = own[0] / -2.0;
        }
        let rect = [x + at[0], y + at[1], own[0], own[1]];
        let layer = layer + child.number("layer").unwrap_or(0.0) as i64;
        push(Placed { node: child, rect, parent: Some(me), layer, alpha, clip }, out);
    }
}

/// The name of the area a dropdown's content has to stay in, when `child` is such content.
fn dropdown_area<'a>(node: &'a Node, child: &Node) -> Option<&'a str> {
    let button = node.children.iter().find(|c| c.kind == "dropdown" && c.text("dropdown_content_control") == Some(&child.name))?;
    button.text("dropdown_area")
}

/// The closest control of this name that `from` lies in.
fn above(out: &[Placed], from: usize, name: &str) -> Option<[f64; 4]> {
    std::iter::successors(Some(from), |i| out[*i].parent).find(|i| out[*i].node.name == name).map(|i| out[i].rect)
}

/// Whether a grid starts a new row once its width is full.
fn rows_wrap(grid: &Node) -> bool {
    grid.text("grid_rescaling_type") == Some("horizontal")
}

fn columns(room: f64, cell: f64) -> f64 {
    if cell > 0.0 { (room / cell + 0.001).floor().max(1.0) } else { 1.0 }
}

/// Where a grid puts one cell.
fn grid_place(grid: &Node, child: &Node, room: [f64; 2], own: [f64; 2]) -> [f64; 2] {
    let dims = pair(grid.props.get("grid_dimensions"));
    let step = dims.map_or(own, |d| [room[0] / d[0].max(1.0), room[1] / d[1].max(1.0)]);
    let at = match (pair(child.props.get("grid_position")), child.item) {
        (Some(p), _) => p,
        (None, Some(i)) => {
            let columns = columns(room[0], own[0]);
            [i as f64 % columns, (i as f64 / columns).floor()]
        }
        _ => [0.0, 0.0],
    };
    // What does not fill another column is shared by both sides.
    let side = if dims.is_none() && rows_wrap(grid) { ((room[0] - columns(room[0], own[0]) * own[0]) / 2.0).max(0.0) } else { 0.0 };
    [side + at[0] * step[0], at[1] * step[1]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::jsonui_tree::tests::catalog;

    /// The rectangles of every control below a 640 by 400 screen, by name.
    fn rects(controls: &str) -> Vec<(String, [f64; 4])> {
        let ui = format!(
            r#"{{ "namespace": "t", "cell": {{ "type": "panel", "size": [10, 8] }}, "main": {{ "type": "screen", "controls": [ {controls} ] }} }}"#
        );
        let (root, _) = catalog(&ui, None).build("t.main", &Default::default());
        place(&root.unwrap(), [640.0, 400.0]).iter().skip(1).map(|p| (p.node.name.clone(), p.rect)).collect()
    }

    fn check(controls: &str, want: &[[f64; 4]]) {
        let got = rects(controls);
        assert_eq!(got.iter().map(|g| g.1).collect::<Vec<_>>(), want, "{controls}\n{got:?}");
    }

    // Every expected rectangle below was read from the original module for the same input.
    #[test]
    fn sizes_and_anchors() {
        check(r#"{ "a": { "type": "panel", "size": [40, "50%x"] } }"#, &[[300.0, 190.0, 40.0, 20.0]]);
        check(r#"{ "a": { "type": "panel", "size": ["100%", "100%"], "max_size": [50, "20%"] } }"#, &[[295.0, 160.0, 50.0, 80.0]]);
        check(r#"{ "a": { "size": [10, 10], "offset": ["10%", "-20% + 3px"], "anchor_from": "bottom_right", "anchor_to": "top_left" } }"#, &[[704.0, 323.0, 10.0, 10.0]]);
        check(
            r#"{ "a": { "size": ["100%c", "100%c + 3px"], "controls": [ { "b": { "size": [10, 20] } }, { "c": { "size": [30, 4] } }, { "d": { "size": ["50%", 0] } } ] } }"#,
            &[[300.0, 186.5, 40.0, 27.0], [315.0, 190.0, 10.0, 20.0], [305.0, 198.0, 30.0, 4.0], [310.0, 200.0, 20.0, 0.0]],
        );
        check(r#"{ "a": { "type": "label", "text": "hello world foo bar", "size": [50, "default"] } }"#, &[[295.0, 186.5, 50.0, 27.0]]);
    }

    #[test]
    fn stacks_share_what_is_left() {
        check(
            r#"{ "s": { "type": "stack_panel", "orientation": "horizontal", "size": [100, "100%c"], "controls": [
                { "a": { "size": [10, 10] } }, { "b": { "size": ["fill", 5] } }, { "c": { "size": ["fill", 6] } }, { "d": { "size": [5, "100%"] } } ] } }"#,
            &[[270.0, 189.5, 100.0, 21.0], [270.0, 189.5, 10.0, 10.0], [280.0, 189.5, 42.5, 5.0], [322.5, 189.5, 42.5, 6.0], [365.0, 189.5, 5.0, 21.0]],
        );
    }

    #[test]
    fn grids_repeat_their_template() {
        check(
            r#"{ "g": { "type": "grid", "grid_dimensions": [2, 2], "grid_item_template": "t.cell" } }"#,
            &[[310.0, 192.0, 20.0, 16.0], [310.0, 192.0, 10.0, 8.0], [320.0, 192.0, 10.0, 8.0], [310.0, 200.0, 10.0, 8.0], [320.0, 200.0, 10.0, 8.0]],
        );
        // Two cells fit 24 across and share what is left; without cells the room of one row stays.
        let wraps = |max: u32| format!(
            r#"{{ "g": {{ "type": "grid", "size": [24, "default"], "grid_rescaling_type": "horizontal", "maximum_grid_items": {max}, "grid_item_template": "t.cell" }} }}"#
        );
        check(&wraps(3), &[[308.0, 192.0, 24.0, 16.0], [310.0, 192.0, 10.0, 8.0], [320.0, 192.0, 10.0, 8.0], [310.0, 200.0, 10.0, 8.0]]);
        check(&wraps(0), &[[308.0, 196.0, 24.0, 8.0]]);
    }

    #[test]
    fn open_lists_stay_in_their_area() {
        let list = |tall: u32| format!(
            r#"{{ "area": {{ "type": "panel", "size": [100, 50], "controls": [
                {{ "b": {{ "type": "dropdown", "size": [0, 0], "dropdown_area": "area", "dropdown_content_control": "list" }} }},
                {{ "list": {{ "type": "panel", "size": [100, {tall}], "anchor_from": "bottom_left", "anchor_to": "top_left" }} }} ] }} }}"#
        );
        check(&list(20), &[[270.0, 175.0, 100.0, 50.0], [320.0, 200.0, 0.0, 0.0], [270.0, 205.0, 100.0, 20.0]]);
        check(&list(70), &[[270.0, 175.0, 100.0, 50.0], [320.0, 200.0, 0.0, 0.0], [270.0, 165.0, 100.0, 70.0]]);
    }

    #[test]
    fn a_full_stack_drops_what_matters_least() {
        let stack = r#"{ "s": { "type": "stack_panel", "orientation": "horizontal", "use_priority": true, "size": [20, 5], "controls": [
            { "a": { "type": "panel", "size": [15, 5] } }, { "b": { "type": "panel", "size": [4, 5], "priority": 2 } },
            { "c": { "type": "panel", "size": [5, 5], "priority": 1 } } ] } }"#;
        let ui = format!(r#"{{ "namespace": "t", "main": {{ "type": "screen", "controls": [ {stack} ] }} }}"#);
        let (root, _) = catalog(&ui, None).build("t.main", &Default::default());
        let root = root.unwrap();
        let shown: Vec<bool> = place(&root, [640.0, 400.0]).iter().skip(2).map(|p| p.node.visible.get()).collect();
        assert_eq!(shown, [true, false, true]);
    }
}
