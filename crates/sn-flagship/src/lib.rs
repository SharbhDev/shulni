//! Pure-Rust zero-dependency Tier-2 WebGL2 PBR engine for Shulni (`sn-flagship`).

pub mod core;
pub mod world;

pub use crate::core::webgl2::boot::emit_boot_js;
pub use crate::core::webgl2::encoder::FlagshipEngine;
pub use crate::core::webgl2::shaders::total_glsl_bytes;
pub use crate::world::ShulniWorld;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::match3::Match3Game;
    use crate::core::math::{delta_e_ok, simulate_machado_deutan};
    use crate::core::protocol::{GAME_ID_METRO, GAME_ID_VAULT, RC_INVALID_GAME, RC_OK};
    use crate::core::sim::WorldPack;

    #[test]
    fn shulni_world_cvd_budget_and_engine_init_hold() {
        let pal = ShulniWorld.match3_gem_palette(true);
        for i in 0..pal.len() {
            for j in (i + 1)..pal.len() {
                let d = delta_e_ok(
                    simulate_machado_deutan(pal[i]),
                    simulate_machado_deutan(pal[j]),
                );
                assert!(d >= 0.12, "CVD pair ({i},{j}) delta_e_ok={d:.3} < 0.12");
            }
        }
        assert!(total_glsl_bytes() <= 24_576);
        let boot = emit_boot_js();
        assert!(!boot.contains(".style.") && !boot.contains("innerHTML"));
        assert!(boot.contains("dataset.grid"));
        assert!(boot.contains("querySelector('script[data-game-id][data-wasm]')"));
        assert!(matches!(
            FlagshipEngine::new(ShulniWorld, 99, 20_812, 960, 540, 0),
            Err(RC_INVALID_GAME)
        ));
        for gid in [GAME_ID_METRO, GAME_ID_VAULT] {
            let mut e = match FlagshipEngine::new(ShulniWorld, gid, 20_812, 960, 540, 0) {
                Ok(x) => x,
                Err(_) => panic!("init failed"),
            };
            assert_eq!(e.tick(16_667), RC_OK);
            assert!(e.render().is_ok_and(|n| n > 1_000));
            assert!(e.last_draw_calls() <= 40);
        }
        let m = Match3Game::new(ShulniWorld, 20_812, 0, 0);
        assert_eq!(m.size, 8);
    }
}
