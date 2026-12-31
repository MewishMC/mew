//! Pack Check: the native version of PackCheck.vue.
use crate::{cx::*, look::*};
use eframe::egui::*;

#[derive(Default)]
pub struct Page {}

impl Page {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let t = cx.look;
        page(ui, 420.0, true, |ui, width| {
            card(ui, &t, "Pack Check", width, |ui| label(ui, "This page is still being moved to the native version.", 13.0, t.muted));
        });
    }
}
