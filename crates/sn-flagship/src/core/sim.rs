//! Pure-Rust game and repo-specific `WorldPack` trait boundaries.

use crate::core::protocol::InputState;
use crate::core::scene::{HudSnapshot, SceneFrame};

/// Biome palette, geometry accents, and copy supplied per Trinity repository.
pub trait WorldPack: Copy {
    fn runner_title(self) -> &'static str;
    fn match3_title(self) -> &'static str;
    fn runner_bg_fog(self) -> [f32; 3];
    fn runner_light(self) -> [f32; 3];
    fn runner_rail_color(self) -> [f32; 3];
    fn runner_train_color(self) -> [f32; 3];
    fn runner_courier_armor(self) -> [f32; 3];
    fn runner_courier_visor(self) -> [f32; 3];
    fn runner_scarf_color(self) -> [f32; 3];
    fn runner_puddle_strength(self) -> f32;
    fn match3_grid_size(self) -> usize;
    fn match3_gem_palette(self, cvd_safe: bool) -> [[f32; 3]; 6];
    fn match3_board_color(self) -> [f32; 3];
    fn match3_seal_color(self) -> [f32; 3];
    fn match3_taint_color(self) -> [f32; 3];
    fn runner_caption_start(self) -> &'static str;
    fn match3_caption_start(self) -> &'static str;
    fn runner_easter_egg_label(self) -> &'static str;
}

/// Engine-neutral simulation contract implemented by Endless Runner and Match-3.
pub trait FlagshipGame {
    fn tick(&mut self, dt_s: f32, input: InputState, audio: &mut Vec<u8>);
    fn build_scene(&self, frame: &mut SceneFrame);
    fn hud(&self) -> HudSnapshot;
    fn header_flags(&self) -> u32;
}
