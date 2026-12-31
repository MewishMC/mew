//! Pack Editor: the native version of RecolorEditor.vue.
use crate::{cx::*, look::*};
use eframe::egui::*;

#[derive(Default)]
pub struct Page {}

impl Page {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        page(ui, 420.0, true, |ui, width| {
            card(ui, &t, "Pack Editor", width, |ui| label(ui, "This page is still being moved to the native version.", 13.0, t.muted));
        });
    }
}
