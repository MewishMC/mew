//! Home, Recent Packs, About, Changelog and Contact.
use crate::{icon, EDITOR, PORTER, Update, backend::*, cx::*, look::*, pages::settings::rule};
use chrono::{Datelike, Local, NaiveDateTime};
use eframe::egui::*;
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
    /// When the greeting started; it is shown once ever.
    greeting: Option<f64>,
}

impl Home {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        self.recent.update(cx, "GetRecentPacks", "recent-packs-changed");
        let now = ui.input(|i| i.time);
        if !cx.appearance.home_animated {
            cx.appearance.home_animated = true;
            cx.save_appearance();
            self.greeting = Some(now);
        } else if cx.entered {
            self.greeting = None;
        }
        if let Some(start) = self.greeting {
            let age = (now - start) as f32;
            ui.ctx().request_repaint();
            if age < 2.5 {
                ui.set_opacity(age.min(1.0));
                if cx.appearance.backdrop.is_empty() {
                    ui.painter().text(ui.max_rect().center(), Align2::CENTER_CENTER, "Welcome to MEW", bold(33.75), t.accent);
                } else {
                    // A photo can be any brightness, so the text gets a panel there.
                    let size = ui.painter().layout_no_wrap("Welcome to MEW".into(), bold(33.75), t.accent).size() + vec2(57.0, 27.0);
                    let mut ui = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(ui.max_rect().center(), size)));
                    panel(&mut ui, &t, size.x, Margin::symmetric(28, 13), |ui| heading(ui, "Welcome to MEW", 33.75, t.accent));
                }
                return;
            }
            ui.set_opacity((age - 2.5).min(1.0));
            if age > 3.5 {
                self.greeting = None;
            }
        }
        page_at(ui, 600.0, true, 24.0, |ui, width| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            // The two cards stand side by side, or below each other when the window is narrow.
            let (each, stacked) = (width.min(280.0), width < 590.0);
            let tools = [
                ("Pack Porter", "Turn Java Edition resource packs into Bedrock Edition fast and easy.", PORTER),
                ("Pack Editor", "Edit and recolor texture packs to your liking", EDITOR),
            ];
            if stacked {
                for (i, tool) in tools.into_iter().enumerate() {
                    ui.add_space(if i > 0 { 30.0 } else { 0.0 });
                    ui.horizontal(|ui| {
                        ui.add_space((width - each) / 2.0);
                        tool_card(ui, cx, each, tool);
                    });
                }
            } else {
                ui.horizontal_top(|ui| {
                    ui.add_space((width - 590.0) / 2.0);
                    tool_card(ui, cx, each, tools[0]);
                    ui.add_space(30.0);
                    tool_card(ui, cx, each, tools[1]);
                });
            }
            ui.add_space(37.5);
            home_card(ui, &t, "About MEW", width, |ui| {
                ui.add_space(-1.4);
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    para(ui, "MEW helps you work with resource packs faster by automating common tasks and keeping things simple.", 13.125, t.desc, 1.43);
                });
                ui.add_space(6.9);
                let facts = [("Fast", "Quick and smooth performance."), ("User-Friendly", "Simple and accessible for all.")];
                let wide = facts.map(|f| ui.painter().layout_no_wrap(f.1.into(), FontId::proportional(13.125), t.desc).size().x);
                // The space left over goes around both, half as much outside as between.
                let side = (ui.available_width() - wide[0] - wide[1]) / 4.0;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for ((a, b), w) in facts.into_iter().zip(wide) {
                        ui.add_space(side);
                        ui.allocate_ui_with_layout(vec2(w, 46.0), Layout::top_down(Align::Center), |ui| {
                            heading(ui, a, 15.0, t.accent);
                            ui.add(Label::new(RichText::new(b).size(13.125).color(t.desc)).extend());
                        });
                        ui.add_space(side);
                    }
                });
            });
            if !self.recent.items.is_empty() {
                ui.add_space(22.5);
                home_card(ui, &t, "Recent Packs", width, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.spacing_mut().interact_size.y = 18.0;
                    for (i, pack) in self.recent.items.iter().enumerate() {
                        if i > 0 {
                            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.5), Sense::hover());
                            ui.painter().extend(Shape::dotted_line(&[line.left_top() + vec2(0.0, 1.0), line.right_top() + vec2(0.0, 1.0)], t.edge, 4.0, 1.0));
                        }
                        ui.add_space(6.75);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.5;
                            ui.add_space(7.5);
                            ui.label(RichText::new(icon::BOX_OPEN).size(11.25).color(t.accent));
                            ui.add(Label::new(t.coded(text(pack, "name"), FontId::proportional(12.0), t.text2)).wrap());
                        });
                        // The card is a row's padding shorter than the others.
                        ui.add_space(if i + 1 < self.recent.items.len() { 6.75 } else { 0.0 });
                    }
                });
            }
        });
    }
}

/// A Home card that opens a tool and rises a little under the pointer.
fn tool_card(ui: &mut Ui, cx: &mut Cx, width: f32, (title, body, target): (&str, &str, &'static str)) {
    let t = cx.look;
    let id = ui.make_persistent_id(title);
    let up = if ui.ctx().read_response(id).is_some_and(|r| r.hovered()) { -2.0 } else { 0.0 };
    ui.with_visual_transform(emath::TSTransform::from_translation(vec2(0.0, up)), |ui| {
        let rect = home_card(ui, &t, title, width, |ui| {
            ui.set_min_height(39.0);
            para(ui, body, 13.125, t.muted, 1.5);
        }).response.rect;
        let r = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Open {title}")));
        if r.has_focus() {
            ui.painter().rect_stroke(rect, 6, Stroke::new(2.0, t.accent), StrokeKind::Outside);
        }
        if r.clicked() {
            cx.go = Some(target);
        }
    });
}

#[derive(Default)]
pub struct Recent(List);

impl Recent {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        self.0.update(cx, "GetAllRecentPacks", "recent-packs-changed");
        page_at(ui, 840.0, false, 24.0, |ui, width| {
            card(ui, &t, &format!("{}  Recent Packs", icon::CLOCK), width, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                para(ui, "Recently ported packs.", 13.0, t.muted, 1.5);
                ui.add_space(9.0);
                if self.0.items.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(22.0);
                        ui.label(RichText::new(icon::BOX_OPEN).size(32.0).color(t.dim));
                        ui.add_space(7.0);
                        label(ui, "No packs ported yet.", 12.75, t.muted);
                        ui.add_space(7.0);
                    });
                }
                for (i, pack) in self.0.items.iter().enumerate() {
                    if i > 0 {
                        rule(ui, &t);
                    }
                    ui.add_space(10.5);
                    Sides::new().shrink_left().show(
                        ui,
                        |ui| {
                            let (spot, _) = ui.allocate_exact_size(vec2(18.0, 20.25), Sense::hover());
                            ui.painter().text(spot.center(), Align2::CENTER_CENTER, icon::BOX_OPEN, FontId::proportional(12.75), t.accent);
                            ui.add(Label::new(t.coded(text(pack, "name"), semi(13.5), t.text2)).wrap());
                        },
                        |ui| label(ui, &when(text(pack, "timestamp"), Local::now().naive_local()), 11.25, t.muted),
                    );
                    ui.add_space(10.5);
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
        _ if now - d < chrono::TimeDelta::days(7) => format!("{} {time}", d.format("%a")),
        _ => d.format("%b %-d, %Y").to_string(),
    }
}

/// Text with <code> and <strong> marks, as the current app writes its tool descriptions.
fn marked(t: &Look, source: &str, size: f32) -> text::LayoutJob {
    let (mut job, line_height) = (text::LayoutJob::default(), Some(size * 1.65));
    let (mut rest, mut font) = (source, FontId::proportional(size));
    while let Some(i) = rest.find('<') {
        let (plain, tail) = rest.split_at(i);
        let end = tail.find('>').map_or(tail.len(), |e| e + 1);
        job.append(plain, 0.0, TextFormat { font_id: font.clone(), color: t.desc, valign: Align::Center, line_height, ..Default::default() });
        font = match &tail[..end] {
            "<code>" => FontId::monospace(12.0),
            "<strong>" => bold(size),
            _ => FontId::proportional(size),
        };
        rest = &tail[end..];
    }
    job.append(rest, 0.0, TextFormat { font_id: font, color: t.desc, valign: Align::Center, line_height, ..Default::default() });
    job
}

const FACTS: &[(&str, &str, &str)] = &[
    (icon::SHIELD, "Runs entirely offline", "Your files never leave your computer"),
    (icon::BOX_OPEN, "Java → Bedrock", "Porting the pack of your dreams"),
    (icon::BOLT, "Fast & light", "A small native app, no waiting around"),
    (icon::CHALKBOARD_USER, "Beginner friendly", "Wizard-style flows for every task"),
];

const TOOLS: &[(&str, &str, &str)] = &[
    (icon::BOX_OPEN, "Pack Porter", "Upload a <code>.zip</code> or <code>.rar</code> Java texture pack, or paste a MediaFire, Google Drive, MEGA or Modrinth link. MEW converts it to a Bedrock <code>.mcpack</code> in one step."),
    (icon::FOLDER_OPEN, "Multi-Pack Porter", "Paste a MediaFire, Google Drive or MEGA folder link to download and convert every pack inside, or upload a <code>.zip</code> / <code>.rar</code> full of packs. Each pack is saved as soon as it’s done, so nothing is lost if you cancel halfway."),
    (icon::PALETTE, "Pack Editor", "Open textures from any installed pack (edited in place) or from an uploaded <code>.mcpack</code>. Paint with the Brush, Eraser, Paint Bucket, Gradient, Magic Wand, Marquee, and eyedropper tools, shift colors with Hue / Saturation / Brightness, and resize with crisp nearest-neighbor scaling. The Paint.NET-style color picker gives you a color wheel, brightness slider, a shades panel for blending one color across many tones, RGB and HSV sliders with a hex box, and a 48-color palette — right-click a swatch to edit the other color."),
    (icon::VIDEO, "Animated Inventory", "Turn a <code>.gif</code> into an animated inventory for Bedrock. Set the frame duration and empty-area fill, optionally layer an overlay <code>.png</code>, then make a <code>.mcpack</code> or merge it straight into a pack you already have installed."),
    (icon::CLOUD_SUN, "Sky Converter", "Turn images into custom Bedrock skies. <strong>Make a Sky</strong> builds the whole pack from a 360° image; <strong>Port a Sky</strong> slices a Java sky into the faces Bedrock needs. Pick 512px–2048px quality and export a <code>.mcpack</code> or merge it into an installed pack."),
    (icon::EYE, "Pack Viewer", "Browse installed resource packs and preview armor, tools, and items in 3D on a full player model. Custom skins, material tiers, idle and walk animations, and orbit camera controls behave like an in-game render."),
    (icon::FILE_LINES, "Manifest", "Build a Bedrock pack manifest from a ready-made template, regenerate UUIDs, name and describe your pack, and either create a new <code>.mcpack</code> or apply the manifest to any installed pack."),
    (icon::GEAR, "Settings", "Auto-import ported packs straight into your Minecraft resource packs folder, choose a custom output directory, auto-open packs on export, and inject your own manifest description. Pack Editor sessions and Discord Rich Presence status also follow these preferences."),
];

pub fn about(ui: &mut Ui, cx: &mut Cx, update: &mut Update) {
    let t = cx.look;
    page_at(ui, 1020.0, false, 31.5, |ui, width| {
        ui.spacing_mut().item_spacing.y = 15.0;
        card(ui, &t, &format!("{}  About MEW", icon::CIRCLE_INFO), width, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            para(ui, "MEW is a small, easy-to-use program made in Rust and Go that handles the busy work of Minecraft texture packs. Port Java packs to Bedrock, recolor textures, animate inventories, craft custom skies, and preview the result — all on your own computer, fully offline.", 12.75, t.desc, 1.7);
            ui.add_space(12.6);
            if update.available() {
                update_box(ui, cx, update);
                ui.add_space(18.75);
            }
            for (i, (glyph, name, body)) in FACTS.iter().enumerate() {
                if i > 0 {
                    rule(ui, &t);
                }
                ui.add_space(9.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.75;
                    let (spot, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    ui.painter().text(spot.center(), Align2::CENTER_CENTER, *glyph, FontId::proportional(14.25), t.accent);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.7;
                        heading(ui, name, 11.7, t.text2);
                        para(ui, body, 10.8, t.dim, 1.45);
                    });
                });
                ui.add_space(9.0);
            }
            ui.add_space(16.5);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(9.0);
                for (glyph, name, method, args) in [
                    (icon::GITHUB, "GitHub", "OpenDownloadLink", json!([GITHUB])),
                    (icon::DISCORD, "Discord", "OpenDiscordLink", json!([])),
                    (icon::HEART, "Donate", "OpenDonationLink", json!([])),
                ] {
                    if button_in(ui, &t, &format!("{glyph} \u{2009}{name}"), false, 12.75, vec2(15.0, 7.5), None).clicked() {
                        drop(cx.call(method, args));
                    }
                }
            });
        });
        card(ui, &t, &format!("{}  What’s inside", icon::BOX), width, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, (glyph, name, body)) in TOOLS.iter().enumerate() {
                if i > 0 {
                    rule(ui, &t);
                }
                ui.add_space(10.5);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                    ui.painter().rect(rect, 7, t.glow, Stroke::new(1.0, t.accent_light), StrokeKind::Inside);
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, *glyph, FontId::proportional(12.0), t.accent);
                    heading(ui, name, 13.5, t.text2);
                });
                ui.add_space(8.6);
                ui.add(Label::new(marked(&t, body, 12.0)).wrap());
                ui.add_space(10.5);
            }
        });
    });
}

fn update_box(ui: &mut Ui, cx: &mut Cx, update: &mut Update) {
    let t = cx.look;
    let mut start = false;
    let fill = if t.dark { t.surface.lerp_to_gamma(t.accent_dark, 0.55) } else { t.glow };
    Frame::new().fill(fill).stroke(Stroke::new(1.0, t.accent_light)).corner_radius(8).inner_margin(Margin::symmetric(13, 10)).show(ui, |ui| {
        ui.set_width((ui.available_width()).min(534.0));
        let failed = !update.failed.is_empty();
        Sides::new().height(34.0).shrink_left().show(
            ui,
            |ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                ui.painter().rect_filled(rect, 8, t.glow);
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::ARROW_UP, FontId::proportional(13.0), t.accent);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.5;
                    let (title, body) = if failed {
                        ("Update failed".into(), update.failed.clone())
                    } else {
                        (format!("v{} is available", update.version), format!("You’re on v{}. Updating fetches the new build, swaps it in and restarts MEW.", update.current))
                    };
                    heading(ui, &title, 12.0, t.text2);
                    para(ui, &body, 11.25, t.dim, 1.5);
                });
            },
            |ui| {
                if failed && button(ui, &t, "GitHub", true).clicked() {
                    drop(cx.call("OpenDownloadLink", json!([GITHUB])));
                }
                let text = if failed { format!("{} Retry", icon::ROTATE_RIGHT) } else { format!("{} Update now", icon::ARROW_UP) };
                start = ui.add_enabled_ui(update.starting.is_none(), |ui| button(ui, &t, &text, true).clicked()).inner;
            },
        );
    });
    if start {
        update.start(cx);
    }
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
        page_at(ui, 1080.0, false, 31.5, |ui, width| {
            card(ui, &t, &format!("{}  Changelog", icon::CLIPBOARD_LIST), width, |ui| match &self.entries {
                None => _ = label(ui, "Loading releases from GitHub...", 12.75, t.dim),
                Some(list) if list.is_empty() => _ = label(ui, "No changelog entries yet.", 12.75, t.dim),
                Some(list) => for (tag, date, url, lines, commits) in list {
                    ui.spacing_mut().item_spacing.y = 11.25;
                    Frame::new().fill(t.body).stroke(Stroke::new(1.0, t.edge)).corner_radius(10).inner_margin(Margin { left: 15, right: 15, top: 13, bottom: 15 }).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 5.25;
                        ui.add_space(0.5);
                        Sides::new().show(
                            ui,
                            |ui| {
                                heading(ui, &format!("v{tag}"), 13.5, t.accent);
                                label(ui, date, 10.8, t.dim);
                            },
                            |ui| if ui.link(RichText::new("View on GitHub").size(10.8).color(t.accent)).clicked() {
                                drop(cx.call("OpenDownloadLink", json!([url])));
                            },
                        );
                        ui.add_space(3.0);
                        for line in lines {
                            let left = if *commits { 13.5 } else { 0.0 };
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                let (dot, _) = ui.allocate_exact_size(vec2(left, 18.0), Sense::hover());
                                if *commits {
                                    ui.painter().circle_filled(dot.min + vec2(3.5, 9.0), 2.0, t.accent.gamma_multiply(0.8));
                                }
                                para(ui, line, 12.0, t.desc, 1.5);
                            });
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
        card(ui, &t, &format!("{}  Contact", icon::ENVELOPE), width, |ui| para(ui, "Get in touch with the MEW community", 12.75, t.dim, 1.5));
        ui.spacing_mut().item_spacing.y = 12.0;
        let blurple = Color32::from_rgb(0x58, 0x65, 0xf2);
        for (glyph, color, name, body, action, method) in [
            (icon::DISCORD, blurple, "Discord", "Join the MEW community for help, suggestions, and updates.", "Join Server", "OpenDiscordLink"),
            (icon::HEART, t.accent, "Support MEW", "If MEW has been useful to you, consider supporting the development.", "Donate", "OpenDonationLink"),
        ] {
            panel(ui, &t, width, Margin::same(21), |ui| {
                Sides::new().height(48.0).shrink_left().show(
                    ui,
                    |ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
                        ui.painter().rect_filled(rect, 10, color.gamma_multiply(0.15));
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(20.0), color);
                        ui.add_space(7.0);
                        ui.vertical(|ui| {
                            ui.add_space(4.0);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            heading(ui, name, 13.5, t.text2);
                            para(ui, body, 11.25, t.dim, 1.5);
                        });
                    },
                    |ui| if button_in(ui, &t, &format!("{glyph} {action}"), false, 12.75, vec2(13.5, 6.75), None).clicked() {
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
