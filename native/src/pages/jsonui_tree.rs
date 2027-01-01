//! Turns layered JSON UI files into one tree of controls: overrides, inheritance, variables and bindings.
use super::jsonui_parse::*;
use serde_json::{Map, Value};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

const DEPTH: usize = 64;

/// A definition stays text until a screen needs it, because parsed JSON takes about ten times the memory.
struct Def {
    file: usize,
    span: Range<usize>,
    base: Option<String>,
    /// The nested control this changes, for keys such as `screen/panel/button`.
    inside: Vec<String>,
}

#[derive(Default)]
pub struct Catalog {
    files: Vec<String>,
    defs: BTreeMap<String, Vec<Def>>,
    globals: HashMap<String, Value>,
    /// English texts by lower-case key.
    texts: HashMap<String, String>,
}

pub struct Screen {
    pub reference: String,
    pub screen: bool,
}

/// A control after every layer is merged, before variables are filled in.
#[derive(Clone)]
struct Raw {
    base: Option<String>,
    props: Map<String, Value>,
}

#[derive(Default)]
struct Scope {
    vars: HashMap<String, Value>,
    /// Variables that only hold a `|default`, which a default further in replaces.
    weak: HashSet<String>,
    parent: Option<Rc<Scope>>,
}

impl Scope {
    fn get(&self, name: &str) -> Option<&Value> {
        self.vars.get(name).or_else(|| self.parent.as_ref()?.get(name))
    }

    /// Whether the variable was really set, not just given a default.
    fn fixed(&self, name: &str) -> bool {
        if self.vars.contains_key(name) { !self.weak.contains(name) } else { self.parent.as_ref().is_some_and(|p| p.fixed(name)) }
    }
}

pub struct Node {
    pub name: String,
    pub base: Option<String>,
    pub kind: String,
    pub props: Map<String, Value>,
    pub children: Vec<Node>,
    pub visible: Cell<bool>,
    /// The part of its track a scroll bar's box covers.
    pub thumb: Cell<f64>,
    /// Position in the parent's collection, or among the items made from one template.
    pub item: Option<usize>,
    /// What an empty grid would repeat: it keeps the room of one such cell.
    pub cell: Option<Box<Node>>,
    /// Another control decides whether this one shows.
    switched: bool,
}

/// How many cells a grid shows while the game's own data is not there.
fn item_count(props: &Map<String, Value>) -> usize {
    let count = match (pair(props.get("grid_dimensions")), props.get("maximum_grid_items").and_then(Value::as_f64)) {
        (Some([w, h]), _) => w * h,
        _ if props.contains_key("grid_dimension_binding") => 0.0,
        (None, Some(max)) if props.contains_key("grid_rescaling_type") => max,
        _ => 0.0,
    };
    count.min(1000.0) as usize
}

impl Node {
    pub fn text(&self, key: &str) -> Option<&str> {
        self.props.get(key)?.as_str()
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        self.props.get(key)?.as_f64()
    }

    /// Whether the game would move it; the preview draws its first moment.
    pub fn animated(&self) -> bool {
        let named = |v: &Value| v.as_str().is_some_and(|s| s.starts_with('@'));
        self.props.get("anims").and_then(Value::as_array).is_some_and(|a| a.iter().any(named))
            || self.props.values().any(|v| named(v) || v.as_array().is_some_and(|a| a.iter().any(named)))
    }

    fn title(&self) -> String {
        self.base.as_ref().map_or(self.name.clone(), |b| format!("{}@{b}", self.name))
    }
}

fn split(key: &str) -> (&str, Option<String>) {
    match key.split_once('@') {
        Some((name, base)) => (name.trim(), Some(base.trim().to_owned()).filter(|b| !b.is_empty())),
        None => (key.trim(), None),
    }
}

/// The children listed in a `controls` array, as (key, properties).
fn entries(controls: &[Value]) -> impl Iterator<Item = (&String, &Value)> {
    controls.iter().filter_map(|c| c.as_object()?.iter().next())
}

impl Catalog {
    /// `layers` run from the vanilla base up to the pack; each is a list of (path, text).
    pub fn new(layers: Vec<Vec<(String, String)>>) -> Self {
        let mut c = Self::default();
        let mut listed = vec![];
        let mut namespaces = HashMap::new();
        for (path, text) in layers.iter().flatten() {
            match path.as_str() {
                "ui/_ui_defs.json" => {
                    for p in parse(text).as_ref().and_then(|v| v["ui_defs"].as_array()).into_iter().flatten().filter_map(Value::as_str) {
                        if !listed.iter().any(|l| l == p) {
                            listed.push(p.to_owned());
                        }
                    }
                }
                "ui/_global_variables.json" => {
                    if let Some(Value::Object(vars)) = parse(text) {
                        c.globals.extend(vars);
                    }
                }
                "texts/en_US.lang" => c.texts.extend(text.lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
                    let (key, text) = l.split_once('=')?;
                    Some((key.trim().to_lowercase(), text.split("\t#").next()?.trim_end().to_owned()))
                })),
                _ => {}
            }
        }
        let listed: HashSet<String> = listed.into_iter().collect();
        for (path, text) in layers.into_iter().flatten().filter(|f| listed.contains(&f.0)) {
            let Some(members) = Parser::new(&text).members() else { continue };
            let own = members.iter().find(|m| m.key == "namespace").and_then(|m| parse(&text[m.span.clone()])?.as_str().map(str::to_owned));
            let Some(namespace) = own.or_else(|| namespaces.get(&path).cloned()) else { continue };
            for m in members.into_iter().filter(|m| text.as_bytes()[m.span.start] == b'{') {
                let (name, base) = split(&m.key);
                let mut parts = name.split('/').map(str::to_owned);
                let name = format!("{namespace}.{}", parts.next().unwrap_or_default());
                c.defs.entry(name).or_default().push(Def { file: c.files.len(), span: m.span, base, inside: parts.collect() });
            }
            namespaces.insert(path, namespace);
            c.files.push(text);
        }
        c
    }

    /// Every top-level control, screens first.
    pub fn screens(&self) -> Vec<Screen> {
        // Only the type and the base are kept, so listing thousands of controls stays small.
        let kinds: HashMap<&str, (Option<String>, Option<String>)> = self.defs.keys().filter_map(|name| {
            let raw = self.raw(name)?;
            Some((name.as_str(), (raw.props.get("type").and_then(Value::as_str).map(str::to_owned), raw.base)))
        }).collect();
        let is_screen = |name: &str| {
            let mut name = name.to_owned();
            for _ in 0..DEPTH {
                match kinds.get(name.as_str()) {
                    Some((Some(kind), _)) => return kind == "screen",
                    Some((None, Some(base))) => name = qualify(base, namespace(&name)),
                    _ => return false,
                }
            }
            false
        };
        let mut out: Vec<Screen> = kinds.keys().map(|n| Screen { reference: n.to_string(), screen: is_screen(n) }).collect();
        out.sort_by(|a, b| b.screen.cmp(&a.screen).then_with(|| a.reference.cmp(&b.reference)));
        out
    }

    fn raw(&self, name: &str) -> Option<Raw> {
        let mut out: Option<Raw> = None;
        for def in self.defs.get(name)? {
            let Some(Value::Object(props)) = parse(&self.files[def.file][def.span.clone()]) else { continue };
            let raw = out.get_or_insert_with(|| Raw { base: None, props: Map::new() });
            if let Some(target) = descend(&mut raw.props, &def.inside) {
                overlay(target, props);
            }
            if def.inside.is_empty() && def.base.is_some() {
                raw.base = def.base.clone();
            }
        }
        out
    }

    fn translate(&self, node: &mut Node) {
        if node.kind == "label" && node.props.get("localize") != Some(&Value::Bool(false)) {
            if let Some(text) = node.text("text") {
                let text = self.localized(text);
                node.props.insert("text".into(), text.into());
            }
        }
        node.children.iter_mut().for_each(|c| self.translate(c));
    }

    /// A text is a key as a whole, or holds keys written as `%key`.
    fn localized(&self, text: &str) -> String {
        let find = |key: &str| self.texts.get(&key.to_lowercase()).cloned().unwrap_or_else(|| key.to_owned());
        let Some((start, rest)) = text.split_once('%') else { return find(text) };
        rest.split('%').fold(start.to_owned(), |out, part| {
            let end = part.find(char::is_whitespace).unwrap_or(part.len());
            out + &find(&part[..end]) + &part[end..]
        })
    }

    /// Builds the tree of `reference` and lists what could not be resolved.
    pub fn build(&self, reference: &str, context: &Map<String, Value>) -> (Option<Node>, Vec<String>) {
        let mut vars = self.globals.clone();
        vars.extend(context.iter().map(|(k, v)| (format!("${k}"), v.clone())));
        let build = Build { catalog: self, raws: RefCell::default(), notes: RefCell::default() };
        let (space, name) = reference.split_once('.').unwrap_or(("", reference));
        let Some(raw) = build.raw(reference) else { return (None, vec![format!("{reference} not found")]) };
        let place = Place { path: format!("{space}."), space: space.into(), depth: 0 };
        let mut root = build.control(name, raw.base.clone(), &raw.props, &place, &Rc::new(Scope { vars, ..Default::default() }));
        let mut notes = build.notes.into_inner();
        if let Some(root) = &mut root {
            bind(root, &mut notes);
            self.translate(root);
        }
        (root, notes)
    }
}

fn namespace(reference: &str) -> &str {
    reference.split_once('.').map_or("", |r| r.0)
}

fn qualify(base: &str, space: &str) -> String {
    if base.contains('.') { base.into() } else { format!("{space}.{base}") }
}

/// The properties of the child reached by `path`, for overrides of nested controls.
fn descend<'a>(props: &'a mut Map<String, Value>, path: &[String]) -> Option<&'a mut Map<String, Value>> {
    let Some((first, rest)) = path.split_first() else { return Some(props) };
    let child = props.get_mut("controls")?.as_array_mut()?.iter_mut().find_map(|c| {
        let (key, value) = c.as_object_mut()?.iter_mut().next()?;
        (split(key).0 == first).then_some(value)
    })?;
    descend(child.as_object_mut()?, rest)
}

fn overlay(target: &mut Map<String, Value>, props: Map<String, Value>) {
    for (key, value) in props {
        match value {
            Value::Array(list) if key == "modifications" => list.iter().for_each(|m| modify(target, m)),
            value => _ = target.insert(key, value),
        }
    }
}

/// Applies one entry of a `modifications` list.
fn modify(target: &mut Map<String, Value>, m: &Value) {
    let Some(array) = m["array_name"].as_str() else { return };
    let list = target.entry(array).or_insert_with(|| Value::Array(vec![]));
    let Some(list) = list.as_array_mut() else { return };
    let find = |list: &[Value], name: &Value, wanted: &Value| {
        if let Some(name) = name.as_str() {
            return list.iter().position(|c| c.as_object().and_then(|o| o.keys().next()).is_some_and(|k| split(k).0 == name));
        }
        let wanted = wanted.as_object()?;
        list.iter().position(|item| wanted.iter().all(|(k, v)| item.get(k) == Some(v)))
    };
    let value = match &m["value"] {
        Value::Array(items) => items.clone(),
        Value::Null => vec![],
        v => vec![v.clone()],
    };
    let at = find(list, &m["control_name"], &m["where"]);
    let operation = m["operation"].as_str().unwrap_or_default();
    match (operation, at) {
        ("insert_back", _) => list.extend(value),
        ("insert_front", _) => _ = list.splice(0..0, value),
        ("insert_after", Some(i)) => _ = list.splice(i + 1..i + 1, value),
        ("insert_before", Some(i)) => _ = list.splice(i..i, value),
        ("replace", Some(i)) => _ = list.splice(i..=i, value),
        ("remove", Some(i)) => _ = list.remove(i),
        ("swap", Some(i)) => {
            if let Some(j) = find(list, &m["target_control"], &m["target"]) {
                list.swap(i, j);
            }
        }
        ("move_back" | "move_front" | "move_after" | "move_before", Some(i)) => {
            let item = list.remove(i);
            let other = find(list, &m["target_control"], &m["target"]);
            let to = match (operation, other) {
                ("move_back", _) => list.len(),
                ("move_front", _) => 0,
                ("move_after", Some(j)) => j + 1,
                ("move_before", Some(j)) => j,
                _ => i,
            };
            list.insert(to, item);
        }
        _ => {}
    }
}

struct Build<'a> {
    catalog: &'a Catalog,
    raws: RefCell<HashMap<String, Option<Rc<Raw>>>>,
    notes: RefCell<Vec<String>>,
}

#[derive(Clone)]
struct Place {
    /// The dotted name that opens this control's messages.
    path: String,
    space: String,
    depth: usize,
}

impl Build<'_> {
    fn raw(&self, name: &str) -> Option<Rc<Raw>> {
        if let Some(raw) = self.raws.borrow().get(name) {
            return raw.clone();
        }
        let raw = self.catalog.raw(name).map(Rc::new);
        self.raws.borrow_mut().insert(name.into(), raw.clone());
        raw
    }

    fn control(&self, name: &str, base: Option<String>, own: &Map<String, Value>, place: &Place, outer: &Rc<Scope>) -> Option<Node> {
        if place.depth > DEPTH {
            return None;
        }
        // From this control down to its furthest base, each with the namespace it was written in.
        let mut levels: Vec<(String, Rc<Raw>)> = vec![(place.space.clone(), Rc::new(Raw { base: base.clone(), props: own.clone() }))];
        let mut shown_base = None;
        while let Some(next) = levels.last().unwrap().1.base.clone() {
            let next = if next.starts_with('$') {
                let vars = |n: &str| levels[1..].iter().find_map(|l| l.1.props.get(n)).or_else(|| outer.get(n)).cloned();
                match vars(&next) {
                    Some(Value::String(s)) => s,
                    _ => break,
                }
            } else {
                next
            };
            let next = qualify(next.trim_start_matches('@'), &levels.last().unwrap().0);
            shown_base.get_or_insert_with(|| next.clone());
            let Some(raw) = self.raw(&next).filter(|_| levels.len() < DEPTH) else {
                self.notes.borrow_mut().push(format!("{}{name}: base {next} not found", place.path));
                break;
            };
            levels.push((namespace(&next).into(), raw));
        }

        let mut set: HashMap<String, Value> = HashMap::new();
        let mut defaults: HashMap<String, Value> = HashMap::new();
        for (key, value) in levels.iter().flat_map(|l| &l.1.props).filter(|p| p.0.starts_with('$')) {
            match key.strip_suffix("|default") {
                Some(key) if !outer.fixed(key) => _ = defaults.entry(key.into()).or_insert_with(|| value.clone()),
                Some(_) => {}
                None => _ = set.entry(key.clone()).or_insert_with(|| value.clone()),
            }
        }
        let mut weak = HashSet::new();
        for (key, value) in defaults {
            if !set.contains_key(&key) {
                weak.insert(key.clone());
                set.insert(key, value);
            }
        }
        let mut scope = self.scope(&set, outer);
        if levels.iter().any(|l| l.1.props.contains_key("variables")) {
            for (i, (_, level)) in levels.iter().enumerate().rev() {
                let Some(list) = level.props.get("variables").map(|v| self.fill(v, &scope, None)) else { continue };
                let entries = match &list {
                    Value::Array(all) => all.as_slice(),
                    one => std::slice::from_ref(one),
                };
                for entry in entries.iter().filter_map(Value::as_object) {
                    // The original module lets an entry through when its condition is just an unknown variable.
                    if entry.get("requires").is_some_and(|r| !truthy(r) && r.as_str().is_none_or(|s| !s.starts_with('$'))) {
                        continue;
                    }
                    for (key, value) in entry.iter().filter(|e| e.0.starts_with('$')) {
                        if let Some(key) = key.strip_suffix("|default") {
                            if !outer.fixed(key) && !set.contains_key(key) {
                                weak.insert(key.into());
                                set.insert(key.into(), value.clone());
                            }
                        } else if !levels[..i].iter().any(|l| l.1.props.contains_key(key)) {
                            weak.remove(key);
                            set.insert(key.clone(), value.clone());
                        }
                    }
                }
                scope = self.scope(&set, outer);
            }
        }

        scope.weak = weak;
        let scope = Rc::new(scope);
        let mut props: Map<String, Value> = Map::new();
        let mut controls_space = &levels[0].0;
        for (space, level) in levels.iter().rev() {
            for (key, value) in level.props.iter().filter(|p| !p.0.starts_with('$') && p.0 != "variables") {
                if key == "controls" {
                    controls_space = space;
                }
                props.insert(key.clone(), value.clone());
            }
        }
        let path = format!("{}{name}", place.path);
        if props.get("ignored").is_some_and(|v| truthy(&self.fill(v, &scope, None))) {
            return None;
        }
        let controls = props.remove("controls").map(|c| if c.is_string() { self.fill(&c, &scope, None) } else { c });
        let mut missing = vec![];
        for value in props.values_mut() {
            *value = self.fill(value, &scope, Some(&mut missing));
        }
        if !missing.is_empty() {
            missing.sort();
            missing.dedup();
            self.notes.borrow_mut().push(format!("{path}: unresolved $vars: {}", missing.join(", ")));
        }
        let kind = props.get("type").and_then(Value::as_str).unwrap_or_default().to_owned();
        let below = Place { path: format!("{path}/"), space: controls_space.clone(), depth: place.depth + 1 };
        let mut children: Vec<Node> = entries(controls.as_ref().and_then(Value::as_array).map_or(&[], Vec::as_slice)).filter_map(|(key, value)| {
            let (name, base) = split(key);
            // `"$button": {}` with `@space.name` in it stands for that control. The original module does not
            // take a full `name@base` apart here, so neither does this.
            let (name, base) = match scope.get(name).and_then(Value::as_str) {
                Some(key) => match key.strip_prefix('@') {
                    Some(b) => (b.split_once('.').map_or(b, |b| b.1).to_owned(), Some(b.to_owned())),
                    None => (key.to_owned(), base),
                },
                None => (name.to_owned(), base),
            };
            let name = name.as_str();
            self.control(name, base, value.as_object()?, &below, &scope)
        }).collect();
        let mut cell = None;
        if kind == "grid" {
            let count = item_count(&props);
            children.extend(self.items(&props, &below, &scope, count));
            if children.is_empty() && props.contains_key("grid_rescaling_type") {
                // Nothing of this cell is shown, so it has nothing to report either.
                let notes = self.notes.borrow().len();
                cell = self.items(&props, &below, &scope, 1).pop().map(Box::new);
                self.notes.borrow_mut().truncate(notes);
            }
        }
        let dims = pair(props.get("grid_dimensions")).unwrap_or([1.0, 1.0]);
        for child in children.iter_mut().filter(|c| c.item.is_none() && props.contains_key("collection_name")) {
            let place = pair(child.props.get("grid_position")).filter(|_| kind == "grid").map(|p| p[0] + p[1] * dims[0]);
            child.item = child.number("collection_index").or(place).map(|i| i as usize);
        }
        Some(Node { name: name.into(), base: shown_base, kind, props, children, visible: Cell::new(true), thumb: Cell::new(1.0), item: None, cell, switched: false })
    }

    /// The cells a grid makes from its template.
    fn items(&self, props: &Map<String, Value>, place: &Place, scope: &Rc<Scope>, count: usize) -> Vec<Node> {
        let Some(template) = props.get("grid_item_template").and_then(Value::as_str) else { return vec![] };
        let template = qualify(template, &place.space);
        let Some(raw) = self.raw(&template) else { return vec![] };
        let name = template.split_once('.').map_or(template.as_str(), |t| t.1);
        let place = Place { space: namespace(&template).into(), ..place.clone() };
        (0..count).filter_map(|i| {
            let mut node = self.control(name, raw.base.clone(), &raw.props, &place, scope)?;
            node.item = Some(i);
            Some(node)
        }).collect()
    }

    /// Resolves variables that read each other, whatever order they were written in.
    fn scope(&self, set: &HashMap<String, Value>, outer: &Rc<Scope>) -> Scope {
        let mut scope = Scope { parent: Some(outer.clone()), ..Default::default() };
        let mut open = vec![];
        for key in set.keys() {
            self.variable(key, set, &mut scope, &mut open);
        }
        scope
    }

    fn variable(&self, key: &str, set: &HashMap<String, Value>, scope: &mut Scope, open: &mut Vec<String>) {
        if scope.vars.contains_key(key) || open.iter().any(|o| o == key) {
            return;
        }
        let Some(value) = set.get(key) else { return };
        open.push(key.into());
        let mut reads = vec![];
        used(value, &mut reads);
        for name in reads {
            self.variable(&name, set, scope, open);
        }
        open.pop();
        let value = self.fill(value, scope, None);
        scope.vars.insert(key.into(), value);
    }

    /// Replaces variables in a value and works out the expressions that need no bound data.
    fn fill(&self, value: &Value, scope: &Scope, mut missing: Option<&mut Vec<String>>) -> Value {
        match value {
            Value::String(s) if s.starts_with('$') => scope.get(s).cloned().unwrap_or_else(|| {
                if let Some(m) = missing {
                    m.push(s[1..].into());
                }
                value.clone()
            }),
            Value::String(s) if s.starts_with('(') => {
                let get = |n: &str| if n.starts_with('$') { Some(scope.get(n).cloned().unwrap_or(Value::Null)) } else { None };
                evaluate(s, &get).filter(|v| !v.is_null()).unwrap_or_else(|| insert_variables(s, scope).into())
            }
            Value::Array(list) => list.iter().map(|v| self.fill(v, scope, missing.as_deref_mut())).collect(),
            Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), self.fill(v, scope, missing.as_deref_mut()))).collect::<Map<_, _>>().into(),
            v => v.clone(),
        }
    }
}

/// Writes variables into an expression that still waits for bound data.
fn insert_variables(text: &str, scope: &Scope) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        let end = rest[i + 1..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(rest.len(), |e| i + 1 + e);
        match scope.get(&rest[i..end]) {
            Some(Value::String(s)) if s.starts_with(['#', '(']) => out.push_str(s),
            Some(Value::String(s)) => out.push_str(&format!("'{s}'")),
            Some(v) => out.push_str(&v.to_string()),
            None => out.push_str(&rest[i..end]),
        }
        rest = &rest[end..];
    }
    out + rest
}

fn used(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(s) if s.starts_with('$') => out.push(s.clone()),
        Value::String(s) if s.starts_with('(') => out.extend(names(s)),
        Value::Array(list) => list.iter().for_each(|v| used(v, out)),
        Value::Object(map) => map.values().for_each(|v| used(v, out)),
        _ => {}
    }
}

pub fn pair(v: Option<&Value>) -> Option<[f64; 2]> {
    let list = v?.as_array()?;
    Some([list.first()?.as_f64()?, list.get(1)?.as_f64()?])
}

type Bags = HashMap<String, Map<String, Value>>;

/// There is no game behind the preview, so only `property_bag` values and what follows from them are known.
fn bind(root: &mut Node, notes: &mut Vec<String>) {
    let mut bags = Bags::new();
    collect(root, true, &mut bags);
    // Bindings can read each other's targets; three rounds settle the chains found in real screens.
    for _ in 0..3 {
        spread(root, &mut bags);
    }
    let mut sources = Sources::new();
    read(root, &mut sources);
    settle(root, notes, &sources);
}

/// How often the controls of each name are read by bindings of other controls.
type Sources = HashMap<String, usize>;

fn read(node: &Node, out: &mut Sources) {
    for name in node.props.get("bindings").and_then(Value::as_array).into_iter().flatten().filter_map(|b| b["source_control_name"].as_str()) {
        *out.entry(name.into()).or_default() += 1;
    }
    node.children.iter().for_each(|c| read(c, out));
}

/// Whether a toggle in `node` is read by a control that is not.
fn read_outside(node: &Node, all: &Sources) -> bool {
    let mut inside = Sources::new();
    read(node, &mut inside);
    fn any(node: &Node, all: &Sources, inside: &Sources) -> bool {
        node.children.iter().any(|c| c.kind == "toggle" && all.get(&c.name).is_some_and(|n| *n > inside.get(&c.name).copied().unwrap_or(0)) || any(c, all, inside))
    }
    any(node, all, &inside)
}

/// Marks the bag of a toggle that can never be switched on.
const STUCK: &str = "stuck";

fn collect(node: &Node, seen: bool, bags: &mut Bags) {
    bags.entry(node.name.clone()).or_default();
    let seen = seen && node.props.get("visible") != Some(&Value::Bool(false));
    if let Some(Value::Object(bag)) = node.props.get("property_bag") {
        bags.entry(node.name.clone()).or_default().extend(bag.clone());
    }
    if matches!(node.kind.as_str(), "toggle" | "dropdown") {
        let bag = bags.entry(node.name.clone()).or_default();
        bag.entry("#toggle_state").or_insert(checked(node).into());
        if seen && node.text("toggle_group_forced_index").is_some_and(|i| i.starts_with('$')) && node.number("toggle_group_default_selected") == Some(0.0) {
            // Its place in the group never got a value.
            bag.insert(STUCK.into(), true.into());
        }
    }
    node.children.iter().for_each(|c| collect(c, seen, bags));
}

/// Without a game a toggle rests on "checked", unless it has a property bag that says otherwise.
fn checked(node: &Node) -> bool {
    match node.props.get("property_bag").and_then(Value::as_object) {
        Some(bag) if !bag.is_empty() => bag.get("#toggle_state").is_some_and(truthy),
        _ => true,
    }
}

/// What a binding to the game's data makes of `#visible`. Unknown data on its own counts as visible.
fn bound_visible(node: &Node) -> Option<bool> {
    let bindings = node.props.get("bindings")?.as_array()?;
    let b = bindings.iter().find(|b| {
        let target = b["binding_name_override"].as_str().or(b["binding_name"].as_str());
        target == Some("#visible") && b["binding_type"] != "none"
    })?;
    let name = b["binding_name"].as_str()?;
    Some(!name.starts_with('(') || evaluate(name, &|_| Some(Value::Null)).is_none_or(|v| v.is_null() || truthy(&v)))
}

/// A control's bindings to other controls: whose property (its own when None), which, and what it sets here.
fn views(node: &Node) -> impl Iterator<Item = (Option<&str>, &str, &str)> {
    node.props.get("bindings").and_then(Value::as_array).into_iter().flatten()
        .filter_map(|b| Some((b["source_control_name"].as_str(), b["source_property_name"].as_str()?, b["target_property_name"].as_str()?)))
}

fn spread(node: &mut Node, bags: &mut Bags) {
    let (mut found, mut switched) = (vec![], false);
    for (from, source, target) in views(node) {
        let from = from.unwrap_or(&node.name);
        let Some(bag) = bags.get(from).or(if from == node.name { node.props.get("property_bag").and_then(Value::as_object) } else { None }) else { continue };
        // Without the game nothing says whether the other control shows, and an expression counts that as no.
        let v = if source.starts_with('(') {
            evaluate(source, &|n| bag.get(n).cloned().or((n == "#visible").then_some(Value::Null)))
        } else {
            bag.get(source).cloned()
        };
        if let Some(v) = v {
            switched |= target == "#visible" && !bag.contains_key(STUCK);
            found.push((target.to_owned(), v));
        }
    }
    node.switched |= switched;
    if !found.is_empty() {
        let bag = node.props.entry("property_bag").or_insert_with(|| Map::new().into());
        if let Some(bag) = bag.as_object_mut() {
            bag.extend(found.iter().cloned());
        }
        bags.entry(node.name.clone()).or_default().extend(found);
    }
    node.children.iter_mut().for_each(|c| spread(c, bags));
}

fn settle(node: &mut Node, notes: &mut Vec<String>, sources: &Sources) {
    for b in node.props.get("bindings").and_then(Value::as_array).into_iter().flatten() {
        match b["binding_name"].as_str() {
            Some(name) if !name.starts_with(['#', '(']) => notes.push(format!("{}: binding_name `{name}` does not start with `#`", node.title())),
            None if b["binding_type"] == "collection_details" => notes.push(format!("{}: collection_details binding has no binding_name", node.title())),
            _ => {}
        }
    }
    // A grid's cells all say the same, so only the first speaks.
    let mut unheard = vec![];
    let repeats = node.props.contains_key("grid_item_template");
    let bag = node.props.get("property_bag").and_then(Value::as_object).cloned().unwrap_or_default();
    for (key, value) in &mut node.props {
        if key == "bindings" || key == "property_bag" {
            continue;
        }
        if let Some(name) = value.as_str().filter(|s| s.starts_with('#')) {
            *value = bag.get(name).cloned().unwrap_or(Value::Null);
        }
    }
    let bag_visible = bag.get("#visible").map(truthy);
    for (key, value) in bag {
        if let Some(name) = key.strip_prefix('#') {
            if matches!(name, "visible" | "text" | "texture" | "size" | "offset" | "color" | "alpha" | "uv" | "uv_size" | "clip_ratio" | "layer") {
                node.props.insert(name.into(), value);
            }
        }
    }
    let bound = bag_visible.or_else(|| bound_visible(node));
    node.visible.set(bound.unwrap_or_else(|| node.props.get("visible")!= Some(&Value::Bool(false))));
    // Contents stay only where something still depends on them: another control switches this one on,
    // or reads from a control in here.
    let fixed = bound.is_none() && !views(node).any(|v| v.2 == "#visible");
    if !node.visible.get() && !node.switched && !(fixed && read_outside(node, sources)) {
        node.children.clear();
    }
    node.children.iter_mut().for_each(|c| settle(c, if repeats && c.item.unwrap_or(0) > 0 { &mut unheard } else { notes }, sources));
    show_state(node);
}

/// Buttons, text boxes and toggles draw one of their children per state; the preview shows them at rest.
fn show_state(node: &mut Node) {
    let shown = match node.kind.as_str() {
        "button" if node.props.get("enabled") == Some(&Value::Bool(false)) && node.props.contains_key("locked_control") => "locked_control",
        // A disabled text box shows none of its boxes.
        "edit_box" if node.props.get("enabled") == Some(&Value::Bool(false)) => "",
        "button" | "edit_box" | "slider_box" => "default_control",
        "toggle" | "dropdown" if checked(node) => "checked_control",
        "toggle" | "dropdown" => "unchecked_control",
        _ => return,
    };
    let shown = node.text(shown).unwrap_or_default();
    const STATES: &[&str] = &[
        "default_control", "hover_control", "pressed_control", "locked_control", "indent_control",
        "checked_control", "unchecked_control", "checked_hover_control", "unchecked_hover_control",
        "checked_locked_control", "unchecked_locked_control", "checked_locked_hover_control", "unchecked_locked_hover_control",
    ];
    let hidden: Vec<&str> = STATES.iter().filter_map(|s| node.text(s)).filter(|s| *s != shown).collect();
    hide(&node.children, &hidden);
}

fn hide(children: &[Node], names: &[&str]) {
    for child in children {
        if names.contains(&child.name.as_str()) {
            child.visible.set(false);
        } else {
            hide(&child.children, names);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn catalog(ui: &str, over: Option<&str>) -> Catalog {
        let defs = ("ui/_ui_defs.json".to_owned(), r#"{"ui_defs":["ui/t.json"]}"#.to_owned());
        let file = |t: &str| ("ui/t.json".to_owned(), t.to_owned());
        let mut layers = vec![vec![defs, file(ui)]];
        layers.extend(over.map(|o| vec![file(o)]));
        Catalog::new(layers)
    }

    fn texts(ui: &str) -> Vec<String> {
        let (root, _) = catalog(ui, None).build("t.main", &Map::new());
        root.unwrap().children.iter().map(|c| c.text("text").unwrap_or("-").to_owned()).collect()
    }

    #[test]
    fn variables_follow_bedrocks_order() {
        assert_eq!(texts(r#"{ "namespace": "t",
            "soft": { "text": "$v", "$v|default": "soft" }, "hard": { "text": "$v", "$v": "hard" },
            "chain": { "$out": "('<' + $in + '>')", "$in|default": "q", "text": "$out" },
            "main": { "$v": "outer", "controls": [
                { "a@t.soft": {} }, { "b@t.soft": { "$v": "own" } }, { "c@t.hard": {} }, { "d@t.hard": { "$v": "own" } },
                { "e@t.chain": { "$in": "x" } }, { "f@$pick": {} }, { "g": { "ignored": "($v = 'outer')" } },
                { "h": { "text": "$n", "variables": [ { "requires": "($v = 'outer')", "$n": "yes" }, { "requires": "($v = 'no')", "$n": "no" } ] } }
            ] } }"#), ["outer", "own", "hard", "own", "<x>", "-", "yes"]);
    }

    #[test]
    fn a_pack_overrides_vanilla_controls() {
        let c = catalog(
            r#"{ "namespace": "t", "main": { "type": "screen", "size": [1, 1], "layer": 2, "controls": [ { "a": { "controls": [ { "deep": { "text": "old" } } ] } }, { "b": {} } ] } }"#,
            Some(r#"{ "main": { "layer": 5, "modifications": [ { "array_name": "controls", "operation": "insert_before", "control_name": "b", "value": { "new": {} } } ] }, "main/a/deep": { "text": "now" } }"#),
        );
        let (root, notes) = c.build("t.main", &Map::new());
        let root = root.unwrap();
        assert_eq!(root.children.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a", "new", "b"]);
        assert_eq!((root.number("layer"), root.children[0].children[0].text("text"), notes.len()), (Some(5.0), Some("now"), 0));
        assert!(c.screens()[0].screen);
    }

    #[test]
    fn labels_are_translated() {
        let lang = ("texts/en_US.lang".to_owned(), "a.key=four\t## note\n## a.key=no".to_owned());
        let c = Catalog::new(vec![vec![lang]]);
        assert_eq!(["a.key", "A.KEY", "x %a.key y", "a.key b", "7 % 4"].map(|t| c.localized(t)), ["four", "four", "x four y", "a.key b", "7  4"]);
    }

    #[test]
    fn bindings_use_the_property_bag() {
        let (root, _) = catalog(r##"{ "namespace": "t", "main": { "controls": [
            { "game": { "visible": false, "bindings": [ { "binding_name": "#on", "binding_name_override": "#visible" } ] } },
            { "src": { "property_bag": { "#on": false } } },
            { "gone": { "bindings": [ { "source_control_name": "src", "source_property_name": "#on", "target_property_name": "#visible" } ] } },
            { "kept": { "bindings": [ { "source_control_name": "src", "source_property_name": "(not #on)", "target_property_name": "#visible" } ] } },
            { "unknown": { "bindings": [ { "source_property_name": "(not #data)", "target_property_name": "#visible" } ] } }
        ] } }"##, None).build("t.main", &Map::new());
        assert_eq!(root.unwrap().children.iter().map(|c| c.visible.get()).collect::<Vec<_>>(), [true, true, false, true, true]);
    }
}
