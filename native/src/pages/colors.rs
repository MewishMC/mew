//! Colour picker: the native version of the colour panel in RecolorEditor.vue.
use crate::look::*;
use eframe::egui::*;

/// The two colours in the Pack Editor's tool rail, and the Color Picker dialog they open.
pub struct Panel {
    pub primary: [u8; 4],
    pub secondary: [u8; 4],
    open: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self { primary: [255; 4], secondary: [0, 0, 0, 255], open: false }
    }
}

impl Panel {
    /// While the dialog is open the editor's own shortcuts must do nothing.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Draws the swatches and swap button (36 wide, for the tool rail), plus the dialog while it is open.
    pub fn ui(&mut self, _ui: &mut Ui, _t: &Look) {}
}
