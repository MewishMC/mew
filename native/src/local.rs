//! The everyday calls, answered in the window itself so MEW's Go code only runs for real work.
//! Each gives the same answer as the Go method of the same name.
use crate::{backend::Outcome, look::to_data_uri, settings::data_dir};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use serde_json::{Map, Value, json};
use std::{fs, io, path::{Component, Path, PathBuf}};

type Call = fn(&[Value]) -> Outcome;

pub fn find(method: &str) -> Option<Call> {
    Some(match method {
        "GetRecentPacks" => |_| Ok(recent(5)),
        "GetAllRecentPacks" => |_| Ok(recent(usize::MAX)),
        "GetInstalledPacks" => |_| Ok(installed()),
        "GetInstalledPacksDetailed" => |_| Ok(detailed()),
        "GetPackListWithInfo" => |_| Ok(list(&packs_path())),
        "GetPackCache" => |_| Ok(cache()),
        "GetPackCacheList" => |a| Ok(list(&match text(a, 0) {
            "" => cache_path(),
            path => path.into(),
        })),
        "GetPackThumb" => |a| thumb(text(a, 0), text(a, 1), text(a, 2)),
        "DetectMinecraftPaths" => |_| Ok(detected().into_iter().map(|(name, path)| json!({ "name": name, "path": path })).collect()),
        _ => return None,
    })
}

fn text(args: &[Value], i: usize) -> &str {
    args.get(i).and_then(Value::as_str).unwrap_or_default()
}

fn env(name: &str) -> PathBuf {
    std::env::var_os(name).unwrap_or_default().into()
}

/// A file as JSON. Broken text is patched up first, as Go does.
fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&String::from_utf8_lossy(&fs::read(path).ok()?)).ok()
}

fn recent(most: usize) -> Value {
    let all = read_json(&data_dir().join("Recent_Packs").join("recent_packs.json"));
    let Some(Value::Array(mut all)) = all else { return json!([]) };
    all.truncate(most);
    Value::Array(all)
}

// ---- where the packs are ----

fn setting(key: &str) -> String {
    let all = read_json(&data_dir().join("Settings").join("settings.json"));
    all.and_then(|v| Some(v[key].as_str()?.to_owned())).unwrap_or_default()
}

fn resource_packs(root: PathBuf) -> PathBuf {
    root.join("games").join("com.mojang").join("resource_packs")
}

fn version(label: &str) -> [u32; 4] {
    let mut out = [0; 4];
    for (to, part) in out.iter_mut().zip(label.trim_start_matches(['v', 'V']).split('.')) {
        *to = part.parse().unwrap_or(0);
    }
    out
}

/// LeviLauncher's resource_packs folders, newest version first.
fn levi() -> Vec<([u32; 4], String, PathBuf)> {
    let mut all: Vec<_> = names(&env("APPDATA").join("levilauncher.exe").join("versions")).into_iter().filter_map(|(name, path)| {
        let path = resource_packs(path.join("Minecraft Bedrock").join("Users").join("Shared"));
        path.is_dir().then(|| (version(&name), format!("Minecraft (LeviLauncher {name})"), path))
    }).collect();
    all.sort_by_key(|l| std::cmp::Reverse(l.0));
    all
}

fn levi_version(path: &str) -> Option<[u32; 4]> {
    const MARK: &str = "/levilauncher.exe/versions/";
    let path = path.replace('\\', "/");
    let at = path.to_ascii_lowercase().find(MARK)? + MARK.len();
    path[at..].split('/').next().filter(|v| !v.is_empty()).map(version)
}

fn detected() -> Vec<(String, PathBuf)> {
    let shared = |app: &str| resource_packs(env("APPDATA").join(app).join("Users").join("Shared"));
    let uwp = resource_packs(env("LOCALAPPDATA").join("Packages").join("Microsoft.MinecraftUWP_8wekyb3d8bbwe").join("LocalState"));
    let known = [("Minecraft (Windows)", shared("Minecraft Bedrock")), ("Minecraft (Legacy UWP)", uwp), ("Minecraft Preview", shared("Minecraft Bedrock Preview"))];
    known.into_iter().filter(|k| k.1.is_dir()).map(|(n, p)| (n.into(), p)).chain(levi().into_iter().map(|l| (l.1, l.2))).collect()
}

/// The chosen resource_packs folder, or the newest LeviLauncher one when an older one was chosen.
/// The Go code makes the same switch, and is the one that saves it.
fn packs_path() -> PathBuf {
    let chosen = setting("resourcePacksPath");
    if !chosen.is_empty() && Path::new(&chosen).is_dir() {
        if let (Some(old), Some(new)) = (levi_version(&chosen), levi().into_iter().next()) && old < new.0 {
            return new.2;
        }
        return chosen.into();
    }
    detected().into_iter().next().map_or_else(|| resource_packs(env("APPDATA").join("Minecraft Bedrock").join("Users").join("Shared")), |d| d.1)
}

fn cache_path() -> PathBuf {
    match setting("packCachePath") {
        p if p.is_empty() => env("LOCALAPPDATA").join("Temp").join("Minecraft Bedrock").join("minecraftpe").join("packcache").join("resource"),
        p => p.into(),
    }
}

// ---- pack lists ----

/// What is in a folder, by name.
fn names(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut all: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    all.sort();
    all
}

/// The packs in a folder: folders, and .mcpack files someone left there.
fn packs(dir: &Path) -> impl Iterator<Item = (String, PathBuf)> {
    names(dir).into_iter().filter(|(name, path)| name.to_lowercase().ends_with(".mcpack") || fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()))
}

fn installed() -> Value {
    let path = packs_path();
    json!({ "path": path, "found": path.is_dir(), "packs": packs(&path).map(|p| p.0).collect::<Vec<_>>() })
}

fn cache() -> Value {
    let path = cache_path();
    let folders: Vec<_> = packs(&path).filter(|p| p.1.is_dir()).map(|p| p.0).collect();
    json!([{ "name": "Minecraft Pack Cache", "path": path, "found": path.is_dir(), "packs": folders }])
}

fn header(pack: &Path) -> Map<String, Value> {
    match read_json(&pack.join("manifest.json")).map(|mut m| m["header"].take()) {
        Some(Value::Object(h)) => h,
        _ => Map::new(),
    }
}

fn icon(pack: &Path) -> String {
    let found = ["png", "tga", "jpg", "jpeg"].into_iter().map(|e| (e, pack.join(format!("pack_icon.{e}")))).find(|i| i.1.exists());
    let Some((kind, data)) = found.and_then(|(kind, path)| Some((kind, fs::read(path).ok()?))) else { return String::new() };
    match kind {
        "png" => to_data_uri("image/png", &data),
        "tga" => image::load_from_memory_with_format(&data, ImageFormat::Tga).ok().and_then(|i| png(&i)).unwrap_or_default(),
        _ => to_data_uri("image/jpeg", &data),
    }
}

fn png(img: &DynamicImage) -> Option<String> {
    let mut out = io::Cursor::new(vec![]);
    img.write_to(&mut out, ImageFormat::Png).ok()?;
    Some(to_data_uri("image/png", &out.into_inner()))
}

fn detailed() -> Value {
    let path = packs_path();
    let list: Vec<_> = packs(&path).map(|(name, dir)| {
        json!({ "name": name, "description": header(&dir).get("description").and_then(Value::as_str).unwrap_or_default(), "icon": icon(&dir) })
    }).collect();
    json!({ "path": path, "found": path.is_dir(), "packs": list })
}

fn size(path: &Path) -> u64 {
    fs::read_dir(path).into_iter().flatten().flatten().map(|e| match e.metadata() {
        Ok(m) if m.is_dir() => size(&e.path()),
        Ok(m) => m.len(),
        Err(_) => 0,
    }).sum()
}

fn list(base: &Path) -> Value {
    packs(base).filter_map(|(name, dir)| {
        let meta = fs::metadata(&dir).ok()?;
        let header = header(&dir);
        let text = |k: &str| header.get(k).and_then(Value::as_str).unwrap_or_default();
        let shown = if text("name").is_empty() { &name } else { text("name") };
        let changed: chrono::DateTime<chrono::Local> = meta.modified().ok()?.into();
        Some(json!({
            "name": shown, "description": text("description"), "iconURI": icon(&dir), "size": if meta.is_dir() { size(&dir) } else { meta.len() },
            "modTime": changed.format("%Y-%m-%d %H:%M:%S").to_string(), "dirName": name,
        }))
    }).collect()
}

// ---- thumbnails ----

/// A texture of an installed or cached pack, scaled to fit 128 pixels and centred.
fn thumb(pack: &str, file: &str, base: &str) -> Outcome {
    if pack.is_empty() || pack.contains("..") || pack.contains(['/', '\\']) {
        return Err("invalid pack name".into());
    }
    let inside = Path::new(file.trim());
    if file.trim().is_empty() || !inside.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err("invalid path".into());
    }
    let base = if base.is_empty() { packs_path() } else { base.into() };
    let path = base.join(pack).join(inside);
    let data = fs::read(&path).map_err(|e| e.to_string())?;
    let tga = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tga"));
    let img = if tga { image::load_from_memory_with_format(&data, ImageFormat::Tga) } else { image::load_from_memory(&data) };
    let img = img.map_err(|e| format!("decode image: {e}"))?.into_rgba8();
    png(&fit(&img).into()).map(Value::from).ok_or_else(|| "the thumbnail could not be made".into())
}

fn fit(img: &RgbaImage) -> RgbaImage {
    const SIDE: u32 = 128;
    let (w, h) = img.dimensions();
    let scale = SIDE as f64 / w.max(h) as f64;
    let (nw, nh) = (((w as f64 * scale) as u32).max(1), ((h as f64 * scale) as u32).max(1));
    let (left, top) = ((SIDE - nw) / 2, (SIDE - nh) / 2);
    RgbaImage::from_fn(SIDE, SIDE, |x, y| match (x.checked_sub(left).filter(|x| *x < nw), y.checked_sub(top).filter(|y| *y < nh)) {
        (Some(x), Some(y)) => *img.get_pixel((2 * x + 1) * w / (2 * nw), (2 * y + 1) * h / (2 * nh)),
        _ => Rgba([0; 4]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levi_versions_are_read_and_ordered() {
        let at = |v: &str| levi_version(&format!(r"C:\x\LeviLauncher.exe\versions\{v}\Minecraft Bedrock"));
        assert!(at("1.21.9") < at("1.21.100") && at("v1.21.9") == at("1.21.9"));
        assert_eq!(levi_version(r"C:\games\resource_packs"), None);
    }

    #[test]
    fn thumbnails_are_centred_and_stay_in_the_pack() {
        let out = fit(&RgbaImage::from_pixel(32, 16, Rgba([1, 2, 3, 255])));
        assert_eq!((out.dimensions(), out.get_pixel(0, 31).0[3], out.get_pixel(0, 32).0[3], out.get_pixel(127, 95).0[3]), ((128, 128), 0, 255, 255));
        for bad in ["../x.png", "C:/x.png", "/x.png", ""] {
            assert!(thumb("pack", bad, "C:/base").is_err_and(|e| e == "invalid path"), "{bad}");
        }
        assert!(thumb("..", "x.png", "C:/base").is_err());
    }

    fn files(dir: &Path, root: &Path, out: &mut Vec<String>) {
        for (_, p) in names(dir) {
            if p.is_dir() {
                files(&p, root, out);
            } else if p.extension().is_some_and(|e| e == "png" || e == "tga") {
                out.push(p.strip_prefix(root).unwrap().to_string_lossy().into_owned());
            }
        }
    }

    /// Go writes an empty list as null, its paths may mix slashes, and its PNG encoder packs differently.
    fn tidy(v: &mut Value) {
        match v {
            Value::Null => *v = json!([]),
            Value::Array(a) => a.iter_mut().for_each(tidy),
            Value::Object(o) => o.values_mut().for_each(tidy),
            Value::String(s) if s.starts_with("data:image/png") => {
                let img = image::load_from_memory(&crate::look::data_uri(s).unwrap()).map(|i| i.into_rgba8());
                *v = img.map_or(json!("broken"), |i| json!([i.width(), i.height(), i.into_raw()]));
            }
            Value::String(s) if s.contains(":\\") || s.contains(":/") => *s = s.replace('\\', "/"),
            _ => {}
        }
    }

    /// Run with MEW_HELPER set to mew-helper.exe and LOCALAPPDATA to a test folder: every answer has to equal the Go code's.
    #[test]
    fn answers_equal_the_go_code() {
        use std::{io::{BufRead, BufReader, Write}, process::{Command, Stdio}};
        let Some(helper) = std::env::var_os("MEW_HELPER") else { return };
        let mut go = Command::new(helper).arg("job").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let mut answers = BufReader::new(go.stdout.take().unwrap()).lines();
        let first = names(&packs_path())[0].0.clone();
        let mut calls: Vec<(&str, Value)> = [
            "GetRecentPacks", "GetAllRecentPacks", "GetInstalledPacks", "GetInstalledPacksDetailed", "GetPackListWithInfo", "GetPackCache", "DetectMinecraftPaths",
        ].map(|m| (m, json!([]))).into();
        calls.push(("GetPackCacheList", json!([packs_path()])));
        let root = packs_path().join(&first);
        let mut found = vec![];
        files(&root, &root, &mut found);
        calls.extend(found.iter().step_by(9).map(|f| ("GetPackThumb", json!([first, f, ""]))));
        let count = calls.len();
        for (method, args) in calls {
            writeln!(go.stdin.as_mut().unwrap(), "{}", json!({ "id": 1, "method": method, "args": args })).unwrap();
            let mut theirs: Value = loop {
                let v: Value = serde_json::from_str(&answers.next().unwrap().unwrap()).unwrap();
                if v["id"] == 1 {
                    break v;
                }
            };
            let ours = find(method).unwrap()(args.as_array().unwrap());
            if method == "GetPackThumb" {
                // Two encoders, so the pixels are compared. A broken texture has to fail in both.
                let pixels = |v: &Value| v.as_str().map(|s| image::load_from_memory(&crate::look::data_uri(s).unwrap()).unwrap().into_rgba8());
                let (theirs, ours) = (pixels(&theirs["value"]), ours.as_ref().ok().and_then(pixels));
                assert_eq!(theirs.is_some(), ours.is_some(), "{args}");
                // Go multiplies colours by their alpha twice on the way, which rounds see-through pixels.
                for (a, b) in theirs.iter().zip(&ours).flat_map(|(a, b)| a.pixels().zip(b.pixels())) {
                    let off = (0..3).map(|i| a.0[i].abs_diff(b.0[i]) as u32).max().unwrap();
                    assert!(a.0[3] == b.0[3] && off * a.0[3] as u32 <= 3 * 255, "{args}: {a:?} {b:?}");
                }
                continue;
            }
            let mut ours = ours.unwrap();
            tidy(&mut ours);
            tidy(&mut theirs["value"]);
            let parts = |v: &Value| v["packs"].as_array().or(v.as_array()).cloned().unwrap_or_default();
            let odd = parts(&ours).into_iter().zip(parts(&theirs["value"])).find(|(a, b)| a != b);
            let show = |v: Value| v.to_string().chars().take(300).collect::<String>();
            assert!(ours == theirs["value"], "{method}: {:?}", odd.map(|(a, b)| (show(a), show(b))));
        }
        go.kill().unwrap();
        println!("{count} answers equal");
    }
}
