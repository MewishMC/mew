//! Home, Recent Packs, About, Changelog and Contact.
use crate::{EDITOR, PORTER, Update, backend::*, cx::*, look::*, pages::settings::rule};
use chrono::{Datelike, Local, NaiveDateTime};
use eframe::egui::*;
use egui_phosphor::fill as icon;
use serde_json::{Value, json};

pub const GITHUB: &str = "https://github.com/MewishMC/mew";

/// A list from the helper, reloaded when its page opens or an event says it changed.
#[derive(Default)]
struct List {
    asked: Option<Reply>,
    items: Vec<Value>,
}

impl List {
    fn update(&mut self, cx: &mut Cx, method: &str, event: &str) {
        if cx.entered || cx.events.iter().any(|e| e.0 == event) {
            self.asked = cx.call(method, json!([]));
        }
        match ready(&mut self.asked) {
            Some(Ok(Value::Array(items))) => self.items = items,
            Some(Ok(_)) => self.items.clear(),
            Some(Err(e)) => cx.error(e),
            None => {}
        }
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

#[derive(Default)]
pub struct Home {
    recent: List,
    opened: Option<f64>,
}

impl Home {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        self.recent.update(cx, "GetRecentPacks", "recent-packs-changed");
        let now = ui.input(|i| i.time);
        let age = (now - *self.opened.get_or_insert(now)) as f32;
        // The greeting is shown once ever; afterwards the page opens at once.
        if !cx.appearance.home_animated {
            ui.ctx().request_repaint();
            if age < 2.5 {
                ui.painter().text(ui.max_rect().center(), Align2::CENTER_CENTER, "Welcome to MEW", bold(34.0), t.accent.gamma_multiply(age.min(1.0)));
                return;
            }
            ui.set_opacity((age - 2.5).min(1.0));
            if age > 3.5 {
                cx.appearance.home_animated = true;
                cx.save_appearance();
            }
        }
        page(ui, 600.0, true, |ui, width| {
            let each = ((width - 30.0) / 2.0).min(280.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space((width - each * 2.0 - 30.0) / 2.0);
                for (i, (title, body, target)) in [
                    ("Pack Porter", "Turn Java Edition resource packs into Bedrock Edition fast and easy.", PORTER),
                    ("Pack Editor", "Edit and recolor texture packs to your liking", EDITOR),
                ].into_iter().enumerate() {
                    ui.add_space(if i > 0 { 30.0 } else { 0.0 });
                    let rect = card(ui, &t, title, each, |ui| {
                        ui.set_min_height(44.0);
                        label(ui, body, 13.0, t.muted);
                    }).response.rect;
                    let r = ui.interact(rect, ui.scope_id().with(title), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Open {title}")));
                    if r.hovered() || r.has_focus() {
                        ui.painter().rect_stroke(rect, 7, Stroke::new(2.0, t.accent), StrokeKind::Inside);
                    }
                    if r.clicked() {
                        cx.go = Some(target);
                    }
                }
            });
            ui.add_space(10.0);
            card(ui, &t, "About MEW", width, |ui| {
                label(ui, "MEW helps you work with resource packs faster by automating common tasks and keeping things simple.", 13.0, t.muted);
                ui.add_space(6.0);
                ui.columns(2, |cols| {
                    for (ui, (a, b)) in cols.iter_mut().zip([("Fast", "Quick and smooth performance."), ("User-Friendly", "Simple and accessible for all.")]) {
                        ui.vertical_centered(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            heading(ui, a, 14.0, t.accent);
                            label(ui, b, 13.0, t.muted);
                        });
                    }
                });
            });
            if !self.recent.items.is_empty() {
                card(ui, &t, "Recent Packs", width, |ui| {
                    for (i, pack) in self.recent.items.iter().enumerate() {
                        if i > 0 {
                            rule(ui, &t);
                        }
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(icon::PACKAGE).size(13.0).color(t.accent));
                            ui.add(Label::new(t.coded(text(pack, "name"), 12.0, t.text2)).truncate());
                        });
                    }
                });
            }
        });
    }
}

#[derive(Default)]
pub struct Recent(List);

impl Recent {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        self.0.update(cx, "GetAllRecentPacks", "recent-packs-changed");
        page(ui, 840.0, false, |ui, width| {
            card(ui, &t, &format!("{}  Recent Packs", icon::CLOCK), width, |ui| {
                label(ui, "Recently ported packs.", 13.0, t.muted);
                if self.0.items.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(16.0);
                        ui.label(RichText::new(icon::PACKAGE).size(30.0).color(t.muted));
                        label(ui, "No packs ported yet.", 12.8, t.muted);
                    });
                }
                for (i, pack) in self.0.items.iter().enumerate() {
                    if i > 0 {
                        rule(ui, &t);
                    }
                    Sides::new().height(24.0).shrink_left().truncate().show(
                        ui,
                        |ui| {
                            ui.label(RichText::new(icon::PACKAGE).size(14.0).color(t.accent));
                            ui.add(Label::new(t.coded(text(pack, "name"), 13.5, t.text2)).truncate());
                        },
                        |ui| label(ui, &when(text(pack, "timestamp"), Local::now().naive_local()), 11.3, t.muted),
                    );
                }
            });
        });
    }
}

/// "Today 3:04 PM", "Yesterday ...", a weekday within a week, else the date.
fn when(stamp: &str, now: NaiveDateTime) -> String {
    let Ok(d) = NaiveDateTime::parse_from_str(&stamp.replace('T', " "), "%Y-%m-%d %H:%M:%S") else {
        return stamp.into();
    };
    let time = d.format("%-I:%M %p");
    match now.num_days_from_ce() - d.num_days_from_ce() {
        0 => format!("Today {time}"),
        1 => format!("Yesterday {time}"),
        2..7 => format!("{} {time}", d.format("%a")),
        _ => d.format("%b %-d, %Y").to_string(),
    }
}

/// Text with <code> and <strong> marks, as the current app writes its tool descriptions.
fn marked(t: &Look, source: &str, size: f32) -> text::LayoutJob {
    let mut job = text::LayoutJob::default();
    let (mut rest, mut font, mut color, mut background) = (source, FontId::proportional(size), t.muted, Color32::TRANSPARENT);
    while let Some(i) = rest.find('<') {
        let (plain, tail) = rest.split_at(i);
        let end = tail.find('>').map_or(tail.len(), |e| e + 1);
        job.append(plain, 0.0, TextFormat { font_id: font.clone(), color, background, ..Default::default() });
        (font, color, background) = match &tail[..end] {
            "<code>" => (FontId::monospace(size - 1.0), t.accent, t.hover3),
            "<strong>" => (bold(size), t.text2, Color32::TRANSPARENT),
            _ => (FontId::proportional(size), t.muted, Color32::TRANSPARENT),
        };
        rest = &tail[end..];
    }
    job.append(rest, 0.0, TextFormat { font_id: font, color, background, ..Default::default() });
    job
}

const FACTS: &[(&str, &str, &str)] = &[
    (icon::SHIELD, "Runs entirely offline", "Your files never leave your computer"),
    (icon::PACKAGE, "Java → Bedrock", "Porting the pack of your dreams"),
    (icon::LIGHTNING, "Fast & light", "A small native app, no waiting around"),
    (icon::CHALKBOARD_TEACHER, "Beginner friendly", "Wizard-style flows for every task"),
];

const TOOLS: &[(&str, &str, &str)] = &[
    (icon::PACKAGE, "Pack Porter", "Upload a <code>.zip</code> or <code>.rar</code> Java texture pack, or paste a MediaFire, Google Drive, MEGA or Modrinth link. MEW converts it to a Bedrock <code>.mcpack</code> in one step."),
    (icon::FOLDER_OPEN, "Multi-Pack Porter", "Paste a MediaFire, Google Drive or MEGA folder link to download and convert every pack inside, or upload a <code>.zip</code> / <code>.rar</code> full of packs. Each pack is saved as soon as it’s done, so nothing is lost if you cancel halfway."),
    (icon::PALETTE, "Pack Editor", "Open textures from any installed pack (edited in place) or from an uploaded <code>.mcpack</code>. Paint with the Brush, Eraser, Paint Bucket, Gradient, Magic Wand, Marquee, and eyedropper tools, shift colors with Hue / Saturation / Brightness, and resize with crisp nearest-neighbor scaling. The Paint.NET-style color picker gives you a color wheel, brightness slider, a shades panel for blending one color across many tones, RGB and HSV sliders with a hex box, and a 48-color palette — right-click a swatch to edit the other color."),
    (icon::VIDEO_CAMERA, "Animated Inventory", "Turn a <code>.gif</code> into an animated inventory for Bedrock. Set the frame duration and empty-area fill, optionally layer an overlay <code>.png</code>, then make a <code>.mcpack</code> or merge it straight into a pack you already have installed."),
    (icon::CLOUD_SUN, "Sky Converter", "Turn images into custom Bedrock skies. <strong>Make a Sky</strong> builds the whole pack from a 360° image; <strong>Port a Sky</strong> slices a Java sky into the faces Bedrock needs. Pick 512px–2048px quality and export a <code>.mcpack</code> or merge it into an installed pack."),
    (icon::EYE, "Pack Viewer", "Browse installed resource packs and preview armor, tools, and items in 3D on a full player model. Custom skins, material tiers, idle and walk animations, and orbit camera controls behave like an in-game render."),
    (icon::FILE_TEXT, "Manifest", "Build a Bedrock pack manifest from a ready-made template, regenerate UUIDs, name and describe your pack, and either create a new <code>.mcpack</code> or apply the manifest to any installed pack."),
    (icon::GEAR, "Settings", "Auto-import ported packs straight into your Minecraft resource packs folder, choose a custom output directory, auto-open packs on export, and inject your own manifest description. Pack Editor sessions and Discord Rich Presence status also follow these preferences."),
];

pub fn about(ui: &mut Ui, cx: &mut Cx, update: &mut Update) {
    let t = cx.look;
    page(ui, 1020.0, false, |ui, width| {
        card(ui, &t, &format!("{}  About MEW", icon::INFO), width, |ui| {
            label(ui, "MEW is a small, easy-to-use program that handles the busy work of Minecraft texture packs. Port Java packs to Bedrock, recolor textures, animate inventories, craft custom skies, and preview the result — all on your own computer, fully offline.", 12.8, t.muted);
            if update.available() {
                Frame::new().fill(t.accent_soft).stroke(Stroke::new(1.0, t.accent_light)).corner_radius(8).inner_margin(10).show(ui, |ui| {
                    ui.set_max_width(540.0);
                    update.ui(ui, cx);
                });
            }
            for (i, (glyph, name, body)) in FACTS.iter().enumerate() {
                if i > 0 {
                    rule(ui, &t);
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(*glyph).size(16.0).color(t.accent));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        heading(ui, name, 11.8, t.text2);
                        label(ui, body, 11.0, t.muted);
                    });
                });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (glyph, name, method, args) in [
                    (icon::GITHUB_LOGO, "GitHub", "OpenDownloadLink", json!([GITHUB])),
                    (icon::DISCORD_LOGO, "Discord", "OpenDiscordLink", json!([])),
                    (icon::HEART, "Donate", "OpenDonationLink", json!([])),
                ] {
                    if button(ui, &t, &format!("{glyph} {name}"), false).clicked() {
                        drop(cx.call(method, args));
                    }
                }
            });
        });
        card(ui, &t, &format!("{}  What’s inside", icon::CUBE), width, |ui| {
            for (i, (glyph, name, body)) in TOOLS.iter().enumerate() {
                if i > 0 {
                    rule(ui, &t);
                }
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                    ui.painter().rect(rect, 7, t.accent_soft, Stroke::new(1.0, t.accent_light), StrokeKind::Inside);
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, *glyph, FontId::proportional(14.0), t.accent);
                    heading(ui, name, 13.5, t.text2);
                });
                ui.add(Label::new(marked(&t, body, 12.0)).wrap());
            }
        });
    });
}

#[derive(Default)]
pub struct Changelog {
    asked: Option<Reply>,
    /// Tag, date, link, lines, and whether the lines are commits.
    entries: Option<Vec<(String, String, String, Vec<String>, bool)>>,
}

impl Changelog {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        if self.entries.is_none() && self.asked.is_none() {
            self.asked = cx.call("GetChangelog", json!([]));
        }
        if let Some(r) = ready(&mut self.asked) {
            self.entries = Some(r.ok().and_then(|v| v.as_array().map(|l| l.iter().filter_map(entry).collect())).unwrap_or_default());
        }
        page(ui, 1080.0, false, |ui, width| {
            card(ui, &t, &format!("{}  Changelog", icon::LIST_BULLETS), width, |ui| match &self.entries {
                None => _ = label(ui, "Loading releases from GitHub...", 12.8, t.muted),
                Some(list) if list.is_empty() => _ = label(ui, "No changelog entries yet.", 12.8, t.muted),
                Some(list) => for (tag, date, url, lines, commits) in list {
                    Frame::new().fill(t.body).stroke(Stroke::new(1.0, t.track)).corner_radius(10).inner_margin(14).show(ui, |ui| {
                        Sides::new().show(
                            ui,
                            |ui| {
                                heading(ui, &format!("v{tag}"), 13.5, t.accent);
                                label(ui, date, 10.8, t.muted);
                            },
                            |ui| if ui.link(RichText::new("View on GitHub").size(10.8).color(t.accent)).clicked() {
                                drop(cx.call("OpenDownloadLink", json!([url])));
                            },
                        );
                        for line in lines {
                            label(ui, &if *commits { format!("•  {line}") } else { line.clone() }, 12.0, t.muted);
                        }
                    });
                },
            });
        });
    }
}

/// A release's commits, or the lines of its notes when GitHub gave no commits.
fn entry(v: &Value) -> Option<(String, String, String, Vec<String>, bool)> {
    let commits: Vec<String> = v["commits"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(String::from)).collect();
    let from_commits = !commits.is_empty();
    let lines = if from_commits { commits } else {
        text(v, "body").lines().map(str::trim).filter(|l| {
            let low = l.to_lowercase();
            let low = low.trim_start_matches('*');
            !l.is_empty() && !l.starts_with('#') && !low.starts_with("full changelog") && low != "what's changed" && low != "whats changed"
        }).map(|l| l.trim_start_matches("* ").trim_start_matches("- ").to_owned()).collect()
    };
    (!lines.is_empty()).then(|| (text(v, "tag").into(), text(v, "date").into(), text(v, "url").into(), lines, from_commits))
}

pub fn contact(ui: &mut Ui, cx: &mut Cx) {
    let t = cx.look;
    page(ui, 720.0, true, |ui, width| {
        card(ui, &t, &format!("{}  Contact", icon::ENVELOPE), width, |ui| label(ui, "Get in touch with the MEW community", 12.8, t.muted));
        let blurple = Color32::from_rgb(0x58, 0x65, 0xf2);
        for (glyph, color, name, body, action, method) in [
            (icon::DISCORD_LOGO, blurple, "Discord", "Join the MEW community for help, suggestions, and updates.", "Join Server", "OpenDiscordLink"),
            (icon::HEART, t.accent, "Support MEW", "If MEW has been useful to you, consider supporting the development.", "Donate", "OpenDonationLink"),
        ] {
            panel(ui, &t, width, Margin::same(19), |ui| {
                Sides::new().height(48.0).shrink_left().show(
                    ui,
                    |ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
                        ui.painter().rect_filled(rect, 10, color.gamma_multiply(0.15));
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(24.0), color);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.add_space(6.0);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            heading(ui, name, 13.5, t.text2);
                            label(ui, body, 11.3, t.muted);
                        });
                    },
                    |ui| if button(ui, &t, &format!("{glyph} {action}"), false).clicked() {
                        drop(cx.call(method, json!([])));
                    },
                );
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_like_the_current_app() {
        let at = |s| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap();
        let now = at("2026-12-31 00:30:00");
        assert_eq!(when("2026-12-31 00:05:00", now), "Today 12:05 AM");
        assert_eq!(when("2026-12-30 23:59:00", now), "Yesterday 11:59 PM");
        assert_eq!(when("2026-12-28 15:04:05", now), "Mon 3:04 PM");
        assert_eq!(when("2025-12-31 15:04:05", now), "Dec 31, 2025");
    }

    #[test]
    fn changelog_falls_back_to_notes() {
        let e = entry(&json!({ "tag": "1", "body": "## What's Changed\n* One\n- Two\n**Full Changelog**: x" })).unwrap();
        assert_eq!((e.3, e.4), (vec!["One".to_owned(), "Two".to_owned()], false));
        assert!(entry(&json!({ "tag": "1", "body": "" })).is_none());
    }
}
