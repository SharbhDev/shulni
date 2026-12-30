#![forbid(unsafe_code)]

use sn_flagship::ShulniWorld;
use sn_flagship::core::blitz::BlitzGame;
use sn_flagship::core::burst::BurstGame;
use sn_flagship::core::climb::ClimbGame;
use sn_flagship::core::dash::DashGame;
use sn_flagship::core::defend::DefendGame;
use sn_flagship::core::dig::DigGame;
use sn_flagship::core::joust::JoustGame;
use sn_flagship::core::protocol::{
    HDR_FLAG_REDUCED_MOTION, IN_BOARD, IN_LEFT, IN_SWAP, InputState, MeshId, OPT_CVD_SAFE,
    OPT_REDUCED_MOTION,
};
use sn_flagship::core::scene::SceneFrame;
use sn_flagship::core::sim::FlagshipGame;
use sn_flagship::core::slice::SliceGame;
use sn_flagship::core::viper::ViperGame;
use sn_flagship::core::vortex::VortexGame;

#[test]
fn dash_sparks_use_world_position_valid_rgb_burst_cap_and_downward_gravity() {
    let mut game = DashGame::new(ShulniWorld, 20_816, 0, 0);
    let mut audio = Vec::new();
    // Move left into the guaranteed gem at (1, 2) (wx = -6.60, wy = 3.08) and trigger mutator.
    game.tick(
        1.0 / 60.0,
        InputState {
            actions: IN_LEFT | IN_BOARD,
            ..InputState::default()
        },
        &mut audio,
    );

    let mut frame = SceneFrame::default();
    game.build_scene(&mut frame);
    let sparks: Vec<_> = frame
        .particles
        .iter()
        .filter(|p| p.mesh == MeshId::CapsuleLimb)
        .copied()
        .collect();
    // Gem pickup emits 10 sparks + SlagBlast mutator emits 16 sparks = 26 (not capped at 16).
    assert_eq!(sparks.len(), 26);

    for p in &sparks {
        assert!(
            p.pos.x < -4.0 && p.pos.y > 2.0,
            "spark spawned at non-world coordinates: {:?}",
            p.pos
        );
        for ch in p.rgb {
            assert!(
                (0.0..=1.0).contains(&ch),
                "spark rgb out of [0, 1] gamut: {:?}",
                p.rgb
            );
        }
    }

    let first_vy_before = sparks[0].vel.y;
    game.tick(1.0 / 60.0, InputState::default(), &mut audio);
    let mut next_frame = SceneFrame::default();
    game.build_scene(&mut next_frame);
    let next_sparks: Vec<_> = next_frame
        .particles
        .iter()
        .filter(|p| p.mesh == MeshId::CapsuleLimb)
        .copied()
        .collect();
    assert_eq!(next_sparks.len(), 26);
    assert!(
        next_sparks[0].vel.y < first_vy_before,
        "spark vertical velocity must decrease under positive gravity: before={first_vy_before}, after={}",
        next_sparks[0].vel.y
    );
}

#[test]
fn burst_bomb_sparks_use_world_position_valid_rgb_and_downward_gravity() {
    let mut game = BurstGame::new(ShulniWorld, 20_816, 0, 0);
    let mut audio = Vec::new();
    // Arm SlagBomb mutator and fire straight up into the orb rack.
    game.tick(
        1.0 / 60.0,
        InputState {
            actions: IN_BOARD | IN_SWAP,
            ..InputState::default()
        },
        &mut audio,
    );
    assert!(game.shot_active());

    let mut landed = false;
    for _ in 0..90 {
        game.tick(1.0 / 60.0, InputState::default(), &mut audio);
        if !game.shot_active() {
            landed = true;
            break;
        }
    }
    assert!(landed, "bomb shot should impact the orb rack");

    let mut frame = SceneFrame::default();
    game.build_scene(&mut frame);
    let sparks: Vec<_> = frame
        .particles
        .iter()
        .filter(|p| p.mesh == MeshId::CapsuleLimb)
        .copied()
        .collect();
    assert_eq!(sparks.len(), 18);
    for p in &sparks {
        assert!(
            p.pos.y > 1.0,
            "bomb spark should spawn near upper orb rack, got {:?}",
            p.pos
        );
        for ch in p.rgb {
            assert!(
                (0.0..=1.0).contains(&ch),
                "bomb spark rgb out of [0, 1] gamut: {:?}",
                p.rgb
            );
        }
    }

    let first_vy_before = sparks[0].vel.y;
    game.tick(1.0 / 60.0, InputState::default(), &mut audio);
    let mut next_frame = SceneFrame::default();
    game.build_scene(&mut next_frame);
    let next_sparks: Vec<_> = next_frame
        .particles
        .iter()
        .filter(|p| p.mesh == MeshId::CapsuleLimb)
        .copied()
        .collect();
    assert!(!next_sparks.is_empty());
    assert!(
        next_sparks[0].vel.y < first_vy_before,
        "burst spark vertical velocity must decrease under positive gravity: before={first_vy_before}, after={}",
        next_sparks[0].vel.y
    );
}

fn assert_runtime_options_sync(game: &mut dyn FlagshipGame, name: &str) {
    let mut audio = Vec::new();
    let mut frame_default = SceneFrame::default();
    let mut frame_cvd = SceneFrame::default();

    game.tick(0.0, InputState::default(), &mut audio);
    assert_eq!(
        game.header_flags() & HDR_FLAG_REDUCED_MOTION,
        0,
        "{name}: reduced motion should start off"
    );
    game.build_scene(&mut frame_default);

    game.tick(
        0.0,
        InputState {
            options: OPT_CVD_SAFE | OPT_REDUCED_MOTION,
            ..InputState::default()
        },
        &mut audio,
    );
    assert_ne!(
        game.header_flags() & HDR_FLAG_REDUCED_MOTION,
        0,
        "{name}: reduced motion must toggle on at runtime"
    );
    game.build_scene(&mut frame_cvd);
    let colors_default: Vec<[f32; 4]> = frame_default.instances.iter().map(|i| i.color).collect();
    let colors_cvd: Vec<[f32; 4]> = frame_cvd.instances.iter().map(|i| i.color).collect();
    assert_ne!(
        colors_default, colors_cvd,
        "{name}: CVD-safe toggle must update rendered palette colors at runtime"
    );

    game.tick(0.0, InputState::default(), &mut audio);
    assert_eq!(
        game.header_flags() & HDR_FLAG_REDUCED_MOTION,
        0,
        "{name}: reduced motion must toggle back off at runtime"
    );
}

#[test]
fn runtime_cvd_and_reduced_motion_options_sync_in_all_eight_games() {
    let mut games: Vec<(&str, Box<dyn FlagshipGame>)> = vec![
        ("blitz", Box::new(BlitzGame::new(ShulniWorld, 20_814, 0, 0))),
        ("climb", Box::new(ClimbGame::new(ShulniWorld, 20_813, 0, 0))),
        (
            "defend",
            Box::new(DefendGame::new(ShulniWorld, 20_812, 0, 0)),
        ),
        ("dig", Box::new(DigGame::new(ShulniWorld, 20_812, 0, 0))),
        ("joust", Box::new(JoustGame::new(ShulniWorld, 20_812, 0, 0))),
        ("slice", Box::new(SliceGame::new(ShulniWorld, 20_814, 0, 0))),
        ("viper", Box::new(ViperGame::new(ShulniWorld, 20_812, 0, 0))),
        (
            "vortex",
            Box::new(VortexGame::new(ShulniWorld, 20_812, 0, 0)),
        ),
    ];
    for (name, game) in &mut games {
        assert_runtime_options_sync(game.as_mut(), name);
    }
}
