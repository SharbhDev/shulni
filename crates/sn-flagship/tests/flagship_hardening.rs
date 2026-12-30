#![forbid(unsafe_code)]

use sn_flagship::ShulniWorld;
use sn_flagship::core::burst::BurstGame;
use sn_flagship::core::dash::DashGame;
use sn_flagship::core::protocol::{IN_BOARD, IN_LEFT, IN_SWAP, InputState, MeshId};
use sn_flagship::core::scene::SceneFrame;
use sn_flagship::core::sim::FlagshipGame;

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
