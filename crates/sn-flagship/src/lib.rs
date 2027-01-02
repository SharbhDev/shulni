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
        assert!(total_glsl_bytes() <= 49_152);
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

    #[test]
    fn foundry_thermal_updraft_crane_and_conveyor_ingot_work() {
        use crate::core::protocol::{IN_ROLL, InputState};
        use crate::core::runner::{Obstacle, ObstacleKind, RunnerGame};
        use crate::core::sim::FlagshipGame;

        let mut r = RunnerGame::new(ShulniWorld, 20_812, 0);
        r.obstacles.clear();
        r.obstacles.push(Obstacle {
            kind: ObstacleKind::ThermalUpdraft,
            lane: 1,
            z: 0.0,
            len: 3.4,
            phase: 0.0,
            triggered: false,
        });
        let s0 = r.score;
        r.tick(0.016, InputState::default(), &mut Vec::new());
        assert!(r.player_vy > 12.8, "updraft must boost jump above normal");
        assert!(r.score >= s0 + 40);

        // Crane ladle is dodgeable by rolling under it.
        let mut r2 = RunnerGame::new(ShulniWorld, 20_812, 0);
        r2.obstacles.clear();
        r2.obstacles.push(Obstacle {
            kind: ObstacleKind::CraneLadle,
            lane: 1,
            z: 0.0,
            len: 1.4,
            phase: 0.0,
            triggered: false,
        });
        r2.tick(
            0.016,
            InputState {
                actions: IN_ROLL,
                ..InputState::default()
            },
            &mut Vec::new(),
        );
        assert!(!r2.game_over);

        // Conveyor row shifts right and bottom-row alloy ingot extracts on gravity.
        let mut m = Match3Game::new(ShulniWorld, 20_812, 0, 0);
        let conv = match m.conveyor_row {
            Some(row) => row,
            None => panic!("expected conveyor row"),
        };
        let orig_first = m.grid[m.idx(conv, 0)];
        m.advance_conveyor_row(&mut Vec::new());
        assert_eq!(
            m.grid[m.idx(conv, 1)].map(|c| c.color),
            orig_first.map(|c| c.color)
        );
        let bot = m.idx(m.size - 1, 0);
        let mut cell = match m.grid[bot] {
            Some(c) => c,
            None => panic!("expected bottom cell"),
        };
        cell.ingot = true;
        cell.sealed = false;
        m.grid[bot] = Some(cell);
        let s_before = m.score;
        m.ingots_left = 1;
        m.apply_gravity_and_refill();
        assert!(m.score >= s_before + 450);
    }

    #[test]
    fn forge_bowl_initializes_rolls_and_knocks_pins() {
        use crate::core::bowl::BowlGame;
        use crate::core::protocol::{GAME_ID_BOWL, IN_SWAP, InputState, OPT_REDUCED_MOTION};
        use crate::core::sim::FlagshipGame;

        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_BOWL, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("bowl init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));
        assert!(e.last_draw_calls() <= 40);

        let mut g = BowlGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                options: OPT_REDUCED_MOTION,
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        for _ in 0..70 {
            g.tick(1.0 / 60.0, InputState::default(), &mut aud);
        }
        assert!(g.standing_pins() < 10);
    }

    #[test]
    fn forge_rink_initializes_hits_and_scores() {
        use crate::core::hockey::HockeyGame;
        use crate::core::protocol::{GAME_ID_HOCKEY, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;

        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_HOCKEY, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("hockey init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));
        assert!(e.last_draw_calls() <= 40);

        let mut g = HockeyGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        g.set_puck_for_test(0.0, -5.2, 0.0, -14.0);
        for _ in 0..6 {
            g.tick(1.0 / 60.0, InputState::default(), &mut aud);
        }
        assert_eq!(g.player_goals(), 1);
    }

    #[test]
    fn forge_stack_initializes_clears_and_renders() {
        use crate::core::protocol::{GAME_ID_STACK, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        use crate::core::stack::StackGame;

        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_STACK, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("stack init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));
        assert!(e.last_draw_calls() <= 40);

        let mut g = StackGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.fill_row_for_test(17);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.lines() >= 1);
    }

    #[test]
    fn forge_maze_initializes_moves_and_renders() {
        use crate::core::maze::MazeGame;
        use crate::core::protocol::{GAME_ID_MAZE, IN_BOARD, IN_LEFT, InputState};
        use crate::core::sim::FlagshipGame;

        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_MAZE, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("maze init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = MazeGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.set_player_for_test(1.0, 1.0);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_LEFT | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.fright_active());
    }

    #[test]
    fn forge_cycle_initializes_steers_and_renders() {
        use crate::core::cycle::CycleGame;
        use crate::core::protocol::{GAME_ID_CYCLE, IN_JUMP, IN_RIGHT, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_CYCLE, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("cycle init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = CycleGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_RIGHT | IN_JUMP,
                ..InputState::default()
            },
            &mut aud,
        );
        for _ in 0..10 {
            g.tick(
                1.0 / 60.0,
                InputState {
                    actions: IN_JUMP,
                    ..InputState::default()
                },
                &mut aud,
            );
        }
        assert_eq!(g.player_dir(), 1);
        assert!(g.score() > 0);
    }

    #[test]
    fn forge_roll_initializes_rolls_and_renders() {
        use crate::core::protocol::{GAME_ID_ROLL, IN_JUMP, IN_RIGHT, IN_SWAP, InputState};
        use crate::core::roll::RollGame;
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_ROLL, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("roll init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = RollGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_JUMP | IN_RIGHT | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        for _ in 0..25 {
            g.tick(
                1.0 / 60.0,
                InputState {
                    actions: IN_JUMP,
                    ..InputState::default()
                },
                &mut aud,
            );
        }
        assert!(g.marble_pos()[2] < -0.2);
    }

    #[test]
    fn forge_cross_initializes_hops_and_renders() {
        use crate::core::cross::CrossGame;
        use crate::core::protocol::{GAME_ID_CROSS, IN_JUMP, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_CROSS, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("cross init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = CrossGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_JUMP | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert_eq!(g.row(), 1);
        assert!(g.score() >= 40);
    }

    #[test]
    fn forge_tank_initializes_fires_and_renders() {
        use crate::core::protocol::{GAME_ID_TANK, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        use crate::core::tank::TankGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_TANK, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("tank init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = TankGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.shells_active() >= 3);
    }

    #[test]
    fn forge_hop_initializes_hops_and_renders() {
        use crate::core::hop::HopGame;
        use crate::core::protocol::{GAME_ID_HOP, IN_LEFT, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_HOP, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("hop init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = HopGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_LEFT | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert_eq!(g.pos(), (1, 0));
        assert!(g.score() >= 65);
    }

    #[test]
    fn forge_invade_initializes_fires_and_renders() {
        use crate::core::invade::InvadeGame;
        use crate::core::protocol::{GAME_ID_INVADE, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_INVADE, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("invade init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = InvadeGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.active_bolts() >= 1);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_bomber_initializes_drops_detonates_and_renders() {
        use crate::core::bomber::BomberGame;
        use crate::core::protocol::{GAME_ID_BOMBER, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_BOMBER, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("bomber init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = BomberGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert_eq!(g.active_bombs(), 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert_eq!(g.active_bombs(), 0);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_meteor_initializes_fires_mutates_and_renders() {
        use crate::core::meteor::MeteorGame;
        use crate::core::protocol::{GAME_ID_METEOR, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_METEOR, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("meteor init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = MeteorGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.active_bolts() >= 1);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_missile_initializes_fires_mutates_and_renders() {
        use crate::core::missile::MissileGame;
        use crate::core::protocol::{GAME_ID_MISSILE, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_MISSILE, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("missile init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = MissileGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.active_bolts() >= 1);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_lander_initializes_thrusts_mutates_and_renders() {
        use crate::core::lander::LanderGame;
        use crate::core::protocol::{GAME_ID_LANDER, IN_BOARD, IN_JUMP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_LANDER, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("lander init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = LanderGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_JUMP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.thrusting());
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_viper_initializes_fires_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_VIPER, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        use crate::core::viper::ViperGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_VIPER, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("viper init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = ViperGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 1);
        assert!(g.segment_count() >= 10);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_vortex_initializes_fires_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_VORTEX, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        use crate::core::vortex::VortexGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_VORTEX, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("vortex init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = VortexGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 1);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_dig_initializes_pumps_mutates_and_renders() {
        use crate::core::dig::DigGame;
        use crate::core::protocol::{GAME_ID_DIG, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_DIG, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("dig init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = DigGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.pumping());
        assert!(g.foe_count() >= 3);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_defend_initializes_fires_mutates_and_renders() {
        use crate::core::defend::DefendGame;
        use crate::core::protocol::{GAME_ID_DEFEND, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_DEFEND, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("defend init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = DefendGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 1);
        assert!(g.foe_count() >= 1);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_joust_initializes_flaps_mutates_and_renders() {
        use crate::core::joust::JoustGame;
        use crate::core::protocol::{GAME_ID_JOUST, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_JOUST, 20_812, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("joust init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = JoustGame::new(ShulniWorld, 20_812, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.vy() > 0.0);
        assert!(g.knight_count() >= 4);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_climb_initializes_jumps_mutates_and_renders() {
        use crate::core::climb::ClimbGame;
        use crate::core::protocol::{GAME_ID_CLIMB, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_CLIMB, 20_813, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("climb init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = ClimbGame::new(ShulniWorld, 20_813, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.vy() > 0.0);
        assert!(g.barrel_count() >= 1);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_blitz_initializes_fires_mutates_and_renders() {
        use crate::core::blitz::BlitzGame;
        use crate::core::protocol::{GAME_ID_BLITZ, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_BLITZ, 20_814, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("blitz init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = BlitzGame::new(ShulniWorld, 20_814, 0, 0);
        let mut aud = Vec::new();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP | IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 1);
        assert!(g.foe_count() >= 4);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_slice_initializes_carves_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_SLICE, IN_BOARD, IN_RIGHT, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        use crate::core::slice::SliceGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_SLICE, 20_814, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("slice init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = SliceGame::new(ShulniWorld, 20_814, 0, 0);
        let mut aud = Vec::new();
        for _ in 0..8 {
            g.tick(
                1.0 / 60.0,
                InputState {
                    actions: IN_RIGHT | IN_SWAP | IN_BOARD,
                    ..InputState::default()
                },
                &mut aud,
            );
        }
        assert!(g.claimed_pct() <= 100);
        assert!(g.sparx_count() >= 2);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_burst_initializes_fires_mutates_and_renders() {
        use crate::core::burst::BurstGame;
        use crate::core::protocol::{GAME_ID_BURST, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_BURST, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("burst init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = BurstGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert!(g.orb_count() >= 15);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.shot_active());
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_dash_initializes_digs_mutates_and_renders() {
        use crate::core::dash::DashGame;
        use crate::core::protocol::{GAME_ID_DASH, IN_BOARD, IN_LEFT, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_DASH, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("dash init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = DashGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert!(g.boulder_count() >= 6);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD | IN_LEFT,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.gem_count() >= 1);
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_slide_initializes_kicks_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_SLIDE, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        use crate::core::slide::SlideGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_SLIDE, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("slide init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = SlideGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert!(g.block_count() >= 5);
        assert!(g.drone_count() >= 3);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.sliding_active());
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_vial_initializes_rotates_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_VIAL, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        use crate::core::vial::VialGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_VIAL, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("vial init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = VialGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        let start_viruses = g.virus_count();
        assert!(start_viruses >= 6);
        assert_eq!(g.pill_orient(), 0);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert_eq!(g.pill_orient(), 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
        assert!(g.virus_count() < start_viruses);
    }

    #[test]
    fn forge_raid_initializes_fires_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_RAID, IN_BOARD, IN_SWAP, InputState};
        use crate::core::raid::RaidGame;
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_RAID, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("raid init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = RaidGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert!(g.target_count() >= 5);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_lode_initializes_digs_mutates_and_renders() {
        use crate::core::lode::LodeGame;
        use crate::core::protocol::{GAME_ID_LODE, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_LODE, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("lode init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = LodeGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert!(g.gold_remaining() >= 6);
        assert!(g.guard_count() >= 2);
        assert_eq!(g.pit_count(), 0);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.pit_count() >= 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_rover_initializes_jumps_fires_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_ROVER, IN_BOARD, IN_JUMP, IN_SWAP, InputState};
        use crate::core::rover::RoverGame;
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_ROVER, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("rover init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = RoverGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert!(g.hazard_count() >= 5);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_JUMP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.jumping());
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 2);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_heli_initializes_flies_fires_mutates_and_renders() {
        use crate::core::heli::HeliGame;
        use crate::core::protocol::{
            GAME_ID_HELI, IN_BOARD, IN_JUMP, IN_RIGHT, IN_SWAP, InputState,
        };
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_HELI, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("heli init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = HeliGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert!(g.bunker_count() >= 3);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_JUMP | IN_RIGHT | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_lift_initializes_rides_fires_mutates_and_renders() {
        use crate::core::lift::LiftGame;
        use crate::core::protocol::{GAME_ID_LIFT, IN_BOARD, IN_ROLL, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_LIFT, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("lift init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = LiftGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert!(g.intel_remaining() >= 4);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_ROLL | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_dive_initializes_swims_fires_mutates_and_renders() {
        use crate::core::dive::DiveGame;
        use crate::core::protocol::{GAME_ID_DIVE, IN_BOARD, IN_ROLL, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_DIVE, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("dive init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = DiveGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert!(g.hazard_count() >= 5);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_ROLL | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_dome_initializes_orbits_fires_mutates_and_renders() {
        use crate::core::dome::DomeGame;
        use crate::core::protocol::{GAME_ID_DOME, IN_BOARD, IN_ROLL, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_DOME, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("dome init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = DomeGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert_eq!(g.ring_segments_alive(), 36);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_ROLL | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_fort_initializes_flies_fires_mutates_and_renders() {
        use crate::core::fort::FortGame;
        use crate::core::protocol::{GAME_ID_FORT, IN_BOARD, IN_ROLL, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_FORT, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("fort init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = FortGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert!(g.target_count() >= 4);
        assert!(g.gate_count() >= 2);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_ROLL | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.bolt_count() >= 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_disc_initializes_throws_parries_mutates_and_renders() {
        use crate::core::disc::DiscGame;
        use crate::core::protocol::{
            GAME_ID_DISC, IN_BOARD, IN_JUMP, IN_ROLL, IN_SWAP, InputState,
        };
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_DISC, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("disc init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = DiscGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert_eq!(g.ai_shields_left(), 3);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_JUMP | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.disc_count() >= 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_ROLL,
                ..InputState::default()
            },
            &mut aud,
        );
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_chef_initializes_moves_peppers_mutates_and_renders() {
        use crate::core::chef::ChefGame;
        use crate::core::protocol::{GAME_ID_CHEF, IN_BOARD, IN_RIGHT, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_CHEF, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("chef init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = ChefGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert_eq!(g.slab_count(), 12);
        assert_eq!(g.pepper_charges(), 4);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_RIGHT | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert_eq!(g.pepper_charges(), 3);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_serve_initializes_pours_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_SERVE, IN_BOARD, IN_JUMP, IN_SWAP, InputState};
        use crate::core::serve::ServeGame;
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_SERVE, 20_816, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("serve init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = ServeGame::new(ShulniWorld, 20_816, 0, 0);
        let mut aud = Vec::new();
        assert_eq!(g.lane_count(), 4);
        assert!(g.patron_count() >= 3);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_JUMP | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mug_count() >= 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_rally_initializes_smokes_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_RALLY, IN_BOARD, IN_RIGHT, IN_SWAP, InputState};
        use crate::core::rally::RallyGame;
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_RALLY, 20_817, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("rally init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = RallyGame::new(ShulniWorld, 20_817, 0, 0);
        let mut aud = Vec::new();
        assert!(g.flag_count() >= 8);
        assert!(g.chaser_count() >= 2);
        let f0 = g.fuel_level();
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_RIGHT | IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.smoke_count() >= 1);
        assert!(g.fuel_level() < f0);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_pipe_initializes_places_mutates_and_renders() {
        use crate::core::pipe::PipeGame;
        use crate::core::protocol::{GAME_ID_PIPE, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_PIPE, 20_818, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("pipe init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = PipeGame::new(ShulniWorld, 20_818, 0, 0);
        let mut aud = Vec::new();
        assert_eq!(g.grid_size(), 7);
        assert_eq!(g.flow_len(), 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.placed_count() >= 2);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_sweep_initializes_reveals_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_SWEEP, IN_BOARD, IN_JUMP, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        use crate::core::sweep::SweepGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_SWEEP, 20_818, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("sweep init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));

        let mut g = SweepGame::new(ShulniWorld, 20_818, 0, 0);
        let mut aud = Vec::new();
        assert_eq!(g.grid_size(), 7);
        assert_eq!(g.mine_count(), 8);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_JUMP,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.revealed_count() >= 1);
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_SWAP,
                ..InputState::default()
            },
            &mut aud,
        );
        g.tick(
            1.0 / 60.0,
            InputState {
                actions: IN_BOARD,
                ..InputState::default()
            },
            &mut aud,
        );
        assert!(g.mutator_active());
    }

    #[test]
    fn forge_push_initializes_pushes_mutates_and_renders() {
        use crate::core::protocol::{GAME_ID_PUSH, IN_BOARD, IN_RIGHT, IN_SWAP, InputState};
        use crate::core::push::PushGame;
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_PUSH, 20_818, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("push init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));
        let mut g = PushGame::new(ShulniWorld, 20_818, 0, 0);
        let mut aud = Vec::new();
        assert_eq!(
            (g.grid_size(), g.crate_count(), g.docked_count()),
            (7, 2, 0)
        );
        let act = |a| InputState {
            actions: a,
            ..InputState::default()
        };
        g.tick(1.0 / 60.0, act(IN_RIGHT), &mut aud);
        assert_eq!(g.moves(), 1);
        g.tick(1.0 / 60.0, act(IN_SWAP), &mut aud);
        assert_eq!(g.moves(), 0);
        g.tick(1.0 / 60.0, act(IN_BOARD), &mut aud);
        assert!(g.mutator_active() && g.docked_count() >= 1);
    }

    #[test]
    fn forge_flip_initializes_flips_diag_mutates_and_renders() {
        use crate::core::flip::FlipGame;
        use crate::core::protocol::{GAME_ID_FLIP, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_FLIP, 20_818, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("flip init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));
        let mut g = FlipGame::new(ShulniWorld, 20_818, 0, 0);
        let mut aud = Vec::new();
        assert_eq!((g.grid_size(), g.cursor(), g.par_moves()), (5, (2, 2), 3));
        let act = |a| InputState {
            actions: a,
            ..InputState::default()
        };
        let before_diag = g.is_lit(1, 1);
        let before_center = g.is_lit(2, 2);
        g.tick(1.0 / 60.0, act(IN_BOARD), &mut aud);
        assert!(g.mutator_active());
        assert_ne!(g.is_lit(1, 1), before_diag);
        assert_ne!(g.is_lit(2, 2), before_center);
        g.tick(1.0 / 60.0, act(0), &mut aud);
        g.tick(1.0 / 60.0, act(IN_SWAP), &mut aud);
        assert_eq!(g.moves(), 1);
    }

    #[test]
    fn forge_lock_initializes_rotates_shim_mutates_and_renders() {
        use crate::core::lock::LockGame;
        use crate::core::protocol::{GAME_ID_LOCK, IN_BOARD, IN_RIGHT, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_LOCK, 20_818, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("lock init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));
        let mut g = LockGame::new(ShulniWorld, 20_818, 0, 0);
        let mut aud = Vec::new();
        assert_eq!((g.ring_count(), g.aligned_count()), (4, 0));
        let act = |a| InputState {
            actions: a,
            ..InputState::default()
        };
        g.tick(1.0 / 60.0, act(IN_RIGHT), &mut aud);
        assert_eq!((g.ring_pos(0), g.moves()), (2, 1));
        g.tick(1.0 / 60.0, act(0), &mut aud);
        g.tick(1.0 / 60.0, act(IN_BOARD), &mut aud);
        assert!(g.mutator_active() && g.aligned_count() >= 1);
    }

    #[test]
    fn forge_beam_initializes_reflects_focus_mutates_and_renders() {
        use crate::core::beam::BeamGame;
        use crate::core::protocol::{GAME_ID_BEAM, IN_BOARD, IN_SWAP, InputState};
        use crate::core::sim::FlagshipGame;
        let mut e = match FlagshipEngine::new(ShulniWorld, GAME_ID_BEAM, 20_818, 960, 540, 0) {
            Ok(x) => x,
            Err(_) => panic!("beam init failed"),
        };
        assert_eq!(e.tick(16_667), RC_OK);
        assert!(e.render().is_ok_and(|n| n > 1_000));
        let mut g = BeamGame::new(ShulniWorld, 20_818, 0, 0);
        let mut aud = Vec::new();
        assert_eq!((g.grid_size(), g.aligned_mirrors()), (6, 0));
        let act = |a| InputState {
            actions: a,
            ..InputState::default()
        };
        g.tick(1.0 / 60.0, act(IN_SWAP), &mut aud);
        assert_eq!(g.aligned_mirrors(), 1);
        g.tick(1.0 / 60.0, act(0), &mut aud);
        g.tick(1.0 / 60.0, act(IN_BOARD), &mut aud);
        assert_eq!(g.stage(), 1);
    }
}
