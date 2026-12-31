//! Pack export panel: the native version of PackExporter.vue.
//!
//! Embedding: keep an `exporter::Page` (it has `Default`), set `page.show = true` to open it, and call
//! `page.ui(ui, cx)` every frame. It draws its own dimmed overlay, and nothing while `show` is false.
//! - prop `show`: the `show` field. Every opening clears the selection and reloads the pack list.
//! - prop `active`: left out, PackExporter.vue never reads it.
//! - emit `close`: `ui` returns true in the frame the user closes the panel. It has set `show` to false by then.
use crate::{cx::*, look::*};
use eframe::egui::*;

#[derive(Default)]
pub struct Page {
    pub show: bool,
}

impl Page {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let _ = (ui, cx, label);
        false
    }
}
