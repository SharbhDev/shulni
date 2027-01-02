//! Shulni-specific `WorldPack` (`forge` foundry runner + `crucible` 8x8 Match-3).

use crate::core::sim::{
    BeamMutator, BlitzMutator, BomberMutator, BowlMutator, BreakerMutator, BurstMutator,
    ChefMutator, ClimbMutator, CrossMutator, CycleMutator, DashMutator, DefendMutator, DigMutator,
    DiscMutator, DiveMutator, DomeMutator, DriftMutator, FlipMutator, FortMutator, GolfMutator,
    HeliMutator, HockeyMutator, HopMutator, InvadeMutator, JoustMutator, LanderMutator,
    LiftMutator, LockMutator, LodeMutator, Match3Mutator, MazeMutator, MeteorMutator,
    MissileMutator, PinballMutator, PipeMutator, PoolMutator, PushMutator, RaidMutator,
    RallyMutator, RollMutator, RoverMutator, RunnerMutator, ServeMutator, SliceMutator,
    SlideMutator, StackMutator, StarMutator, SweepMutator, TankMutator, TowerMutator, VialMutator,
    ViperMutator, VortexMutator, WorldOptics, WorldPack,
};

/// Clean-room Shulni biome definitions for `forge` and `crucible`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShulniWorld;

impl WorldPack for ShulniWorld {
    fn runner_title(self) -> &'static str {
        "FOUNDRY RAIL"
    }

    fn match3_title(self) -> &'static str {
        "ALLOY CRUCIBLE"
    }

    fn breaker_title(self) -> &'static str {
        "FORGE ANVIL"
    }

    fn tower_title(self) -> &'static str {
        "ALLOY CITADEL"
    }

    fn pinball_title(self) -> &'static str {
        "FORGE PISTON"
    }

    fn drift_title(self) -> &'static str {
        "FORGE TURBO"
    }

    fn star_title(self) -> &'static str {
        "FORGE NOVA"
    }

    fn golf_title(self) -> &'static str {
        "FORGE PUTT"
    }

    fn pool_title(self) -> &'static str {
        "FORGE CUE"
    }

    fn bowl_title(self) -> &'static str {
        "FORGE BOWL"
    }

    fn hockey_title(self) -> &'static str {
        "FORGE RINK"
    }

    fn stack_title(self) -> &'static str {
        "FORGE STACK"
    }

    fn maze_title(self) -> &'static str {
        "FORGE MAZE"
    }

    fn cycle_title(self) -> &'static str {
        "FORGE CYCLE"
    }

    fn roll_title(self) -> &'static str {
        "FORGE ROLL"
    }

    fn cross_title(self) -> &'static str {
        "FORGE CROSS"
    }

    fn tank_title(self) -> &'static str {
        "FORGE TANK"
    }

    fn hop_title(self) -> &'static str {
        "FORGE HOP"
    }

    fn invade_title(self) -> &'static str {
        "FORGE INVADE"
    }

    fn bomber_title(self) -> &'static str {
        "FORGE BOMBER"
    }

    fn meteor_title(self) -> &'static str {
        "FORGE METEOR"
    }

    fn missile_title(self) -> &'static str {
        "FORGE MISSILE"
    }

    fn lander_title(self) -> &'static str {
        "FORGE LANDER"
    }

    fn viper_title(self) -> &'static str {
        "FORGE VIPER"
    }

    fn vortex_title(self) -> &'static str {
        "FORGE VORTEX"
    }

    fn dig_title(self) -> &'static str {
        "FORGE DIG"
    }

    fn defend_title(self) -> &'static str {
        "FORGE DEFEND"
    }

    fn joust_title(self) -> &'static str {
        "FORGE JOUST"
    }

    fn climb_title(self) -> &'static str {
        "FORGE CLIMB"
    }

    fn blitz_title(self) -> &'static str {
        "FORGE BLITZ"
    }

    fn slice_title(self) -> &'static str {
        "FORGE SLICE"
    }

    fn burst_title(self) -> &'static str {
        "FORGE BURST"
    }

    fn dash_title(self) -> &'static str {
        "FORGE DASH"
    }

    fn slide_title(self) -> &'static str {
        "FORGE SLIDE"
    }

    fn vial_title(self) -> &'static str {
        "FORGE VIAL"
    }

    fn raid_title(self) -> &'static str {
        "FORGE RAID"
    }

    fn lode_title(self) -> &'static str {
        "FORGE LODE"
    }

    fn rover_title(self) -> &'static str {
        "FORGE ROVER"
    }

    fn heli_title(self) -> &'static str {
        "FORGE HELI"
    }

    fn lift_title(self) -> &'static str {
        "FORGE LIFT"
    }

    fn dive_title(self) -> &'static str {
        "FORGE DIVE"
    }

    fn dome_title(self) -> &'static str {
        "FORGE DOME"
    }

    fn fort_title(self) -> &'static str {
        "FORGE FORT"
    }

    fn disc_title(self) -> &'static str {
        "FORGE DISC"
    }

    fn chef_title(self) -> &'static str {
        "FORGE CHEF"
    }

    fn serve_title(self) -> &'static str {
        "FORGE SERVE"
    }

    fn rally_title(self) -> &'static str {
        "FORGE RALLY"
    }

    fn pipe_title(self) -> &'static str {
        "FORGE PIPE"
    }

    fn sweep_title(self) -> &'static str {
        "FORGE SWEEP"
    }

    fn push_title(self) -> &'static str {
        "FORGE PUSH"
    }

    fn flip_title(self) -> &'static str {
        "FORGE FLIP"
    }

    fn lock_title(self) -> &'static str {
        "FORGE LOCK"
    }

    fn beam_title(self) -> &'static str {
        "FORGE BEAM"
    }

    fn runner_mutator(self) -> RunnerMutator {
        RunnerMutator::FoundryThermal
    }

    fn match3_mutator(self) -> Match3Mutator {
        Match3Mutator::ConveyorIngot
    }

    fn breaker_mutator(self) -> BreakerMutator {
        BreakerMutator::MoltenSlag
    }

    fn tower_mutator(self) -> TowerMutator {
        TowerMutator::SlagMoat
    }

    fn pinball_mutator(self) -> PinballMutator {
        PinballMutator::MagmaBoost
    }

    fn drift_mutator(self) -> DriftMutator {
        DriftMutator::ThermalNitro
    }

    fn star_mutator(self) -> StarMutator {
        StarMutator::PlasmaBeam
    }

    fn golf_mutator(self) -> GolfMutator {
        GolfMutator::MagmaBumper
    }

    fn pool_mutator(self) -> PoolMutator {
        PoolMutator::PowerBreak
    }

    fn bowl_mutator(self) -> BowlMutator {
        BowlMutator::HeavyStrike
    }

    fn hockey_mutator(self) -> HockeyMutator {
        HockeyMutator::MoltenSlapshot
    }

    fn stack_mutator(self) -> StackMutator {
        StackMutator::MoltenRow
    }

    fn maze_mutator(self) -> MazeMutator {
        MazeMutator::MoltenTrail
    }

    fn cycle_mutator(self) -> CycleMutator {
        CycleMutator::SlagBurn
    }

    fn roll_mutator(self) -> RollMutator {
        RollMutator::SlagAnchor
    }

    fn cross_mutator(self) -> CrossMutator {
        CrossMutator::SlagBridge
    }

    fn tank_mutator(self) -> TankMutator {
        TankMutator::SlagMortar
    }

    fn hop_mutator(self) -> HopMutator {
        HopMutator::SlagStamp
    }

    fn invade_mutator(self) -> InvadeMutator {
        InvadeMutator::SlagBarrage
    }

    fn bomber_mutator(self) -> BomberMutator {
        BomberMutator::SlagChain
    }

    fn meteor_mutator(self) -> MeteorMutator {
        MeteorMutator::SlagNova
    }

    fn missile_mutator(self) -> MissileMutator {
        MissileMutator::SlagFlak
    }

    fn lander_mutator(self) -> LanderMutator {
        LanderMutator::SlagBurn
    }

    fn viper_mutator(self) -> ViperMutator {
        ViperMutator::SlagPierce
    }

    fn vortex_mutator(self) -> VortexMutator {
        VortexMutator::SlagBeam
    }

    fn dig_mutator(self) -> DigMutator {
        DigMutator::SlagDrill
    }

    fn defend_mutator(self) -> DefendMutator {
        DefendMutator::SlagBeam
    }

    fn joust_mutator(self) -> JoustMutator {
        JoustMutator::SlagThermal
    }

    fn climb_mutator(self) -> ClimbMutator {
        ClimbMutator::SlagShield
    }

    fn blitz_mutator(self) -> BlitzMutator {
        BlitzMutator::SlagSweep
    }

    fn slice_mutator(self) -> SliceMutator {
        SliceMutator::SlagShield
    }

    fn burst_mutator(self) -> BurstMutator {
        BurstMutator::SlagBomb
    }

    fn dash_mutator(self) -> DashMutator {
        DashMutator::SlagBlast
    }

    fn slide_mutator(self) -> SlideMutator {
        SlideMutator::SlagMelt
    }

    fn vial_mutator(self) -> VialMutator {
        VialMutator::SlagSterilize
    }

    fn raid_mutator(self) -> RaidMutator {
        RaidMutator::SlagNapalm
    }

    fn lode_mutator(self) -> LodeMutator {
        LodeMutator::SlagCavity
    }

    fn rover_mutator(self) -> RoverMutator {
        RoverMutator::SlagTurbo
    }

    fn heli_mutator(self) -> HeliMutator {
        HeliMutator::SlagRotor
    }

    fn lift_mutator(self) -> LiftMutator {
        LiftMutator::SlagDrop
    }

    fn dive_mutator(self) -> DiveMutator {
        DiveMutator::SlagTorpedo
    }

    fn dome_mutator(self) -> DomeMutator {
        DomeMutator::SlagNova
    }

    fn fort_mutator(self) -> FortMutator {
        FortMutator::SlagSalvo
    }

    fn disc_mutator(self) -> DiscMutator {
        DiscMutator::SlagSplit
    }

    fn chef_mutator(self) -> ChefMutator {
        ChefMutator::SlagDrop
    }

    fn serve_mutator(self) -> ServeMutator {
        ServeMutator::SlagPour
    }

    fn rally_mutator(self) -> RallyMutator {
        RallyMutator::SlagTurbo
    }

    fn pipe_mutator(self) -> PipeMutator {
        PipeMutator::SlagCross
    }

    fn sweep_mutator(self) -> SweepMutator {
        SweepMutator::SlagScan
    }

    fn push_mutator(self) -> PushMutator {
        PushMutator::SlagHoist
    }

    fn flip_mutator(self) -> FlipMutator {
        FlipMutator::SlagDiag
    }

    fn lock_mutator(self) -> LockMutator {
        LockMutator::SlagShim
    }

    fn beam_mutator(self) -> BeamMutator {
        BeamMutator::SlagFocus
    }

    fn runner_bg_fog(self) -> [f32; 3] {
        [0.032, 0.012, 0.014]
    }

    fn runner_light(self) -> [f32; 3] {
        [1.0, 0.78, 0.48]
    }

    fn runner_rail_color(self) -> [f32; 3] {
        [0.22, 0.16, 0.14]
    }

    fn runner_train_color(self) -> [f32; 3] {
        [0.045, 0.034, 0.040]
    }

    fn runner_courier_armor(self) -> [f32; 3] {
        [0.055, 0.042, 0.048]
    }

    fn runner_courier_visor(self) -> [f32; 3] {
        [1.0, 0.52, 0.14]
    }

    fn runner_scarf_color(self) -> [f32; 3] {
        [0.98, 0.80, 0.22]
    }

    fn runner_puddle_strength(self) -> f32 {
        0.64
    }

    fn match3_grid_size(self) -> usize {
        8
    }

    fn match3_gem_palette(self, cvd_safe: bool) -> [[f32; 3]; 6] {
        if cvd_safe {
            [
                [0.98, 0.94, 0.96],
                [0.00, 0.45, 0.70],
                [0.95, 0.62, 0.00],
                [0.00, 0.64, 0.44],
                [0.86, 0.54, 0.80],
                [0.18, 0.22, 0.30],
            ]
        } else {
            [
                [0.98, 0.42, 0.14], // Molten copper
                [0.18, 0.56, 0.98], // Cobalt sapphire
                [0.98, 0.82, 0.22], // Brass amber
                [0.22, 0.80, 0.56], // Verdigris jade
                [0.78, 0.38, 0.92], // Tempered violet
                [0.90, 0.92, 0.96], // Brushed steel
            ]
        }
    }

    fn match3_board_color(self) -> [f32; 3] {
        [0.10, 0.07, 0.07]
    }

    fn match3_seal_color(self) -> [f32; 3] {
        [0.96, 0.68, 0.18]
    }

    fn match3_taint_color(self) -> [f32; 3] {
        [0.72, 0.16, 0.14]
    }

    fn runner_caption_start(self) -> &'static str {
        "Swipe or use Arrows/WASD. Space rides updrafts, Down rolls, B deploys Board."
    }

    fn match3_caption_start(self) -> &'static str {
        "Drag or tap adjacent ingots. Clear crucible seals and beat the heat target."
    }

    fn breaker_caption_start(self) -> &'static str {
        "Move mouse/touch or Arrows/AD. Space/click launches molten ball or lasers."
    }

    fn tower_caption_start(self) -> &'static str {
        "Move pointer or Arrows/WASD. Space/click builds on slag moat; B/1-4 picks tower."
    }

    fn pinball_caption_start(self) -> &'static str {
        "Space/Down launches plunger. Left/Right (A/D or Z//) flip; B nudges."
    }

    fn drift_caption_start(self) -> &'static str {
        "Up/W accelerates, Left/Right steer, Space drifts, B fires Nitro."
    }

    fn star_caption_start(self) -> &'static str {
        "Arrows/WASD fly, Space fires twin plasma bolts, B triggers Nova Roll."
    }

    fn golf_caption_start(self) -> &'static str {
        "Arrows/pointer aim, Up/Down adjust power, Space/click putts, B toggles Precision Grip."
    }

    fn pool_caption_start(self) -> &'static str {
        "Arrows/pointer aim, Up/Down power, Space/click shoots, B toggles Fine Aim."
    }

    fn bowl_caption_start(self) -> &'static str {
        "Arrows/pointer aim and spin, Up/Down power, Space/click bowls, B toggles Heavy Strike."
    }

    fn hockey_caption_start(self) -> &'static str {
        "Mouse or WASD/Arrows steer mallet, Space/click arms Molten Slapshot, B toggles guide. First to 7."
    }

    fn stack_caption_start(self) -> &'static str {
        "A/D shift, W/Up rotate, S/Down soft drop, Space hard drop, B Molten Row melt. 40 lines."
    }

    fn maze_caption_start(self) -> &'static str {
        "WASD/Arrows move, collect Power Cores to stun Sentinels, B Molten Trail. Clear the maze."
    }

    fn cycle_caption_start(self) -> &'static str {
        "A/D or Left/Right steer 90 deg, W/Up turbo, Space/B Slag Burn melts enemy ribbons."
    }

    fn roll_caption_start(self) -> &'static str {
        "WASD/Arrows tilt marble, Space/B activates Slag Anchor molten grip. Reach the vortex."
    }

    fn cross_caption_start(self) -> &'static str {
        "WASD/Arrows hop lanes, Space/B deploys Slag Bridge over plasma river. Reach sanctuary."
    }

    fn tank_caption_start(self) -> &'static str {
        "Arrows/WASD drive and steer, Space/click fires shell, B fires Slag Mortar volley."
    }

    fn hop_caption_start(self) -> &'static str {
        "WASD/Arrows hop diagonals across the pyramid, Space/B triggers Slag Stamp."
    }

    fn invade_caption_start(self) -> &'static str {
        "Arrows/AD strafe, Space/click fires plasma, B triggers Slag Barrage."
    }

    fn bomber_caption_start(self) -> &'static str {
        "WASD/Arrows move, Space/click drops bomb, B detonates Slag Chain."
    }

    fn meteor_caption_start(self) -> &'static str {
        "A/D rotate, W/Up thrust, Space/click fires plasma, B triggers Slag Nova."
    }

    fn missile_caption_start(self) -> &'static str {
        "Mouse or WASD/Arrows aim reticle, Space/click launches interceptor, B arms Slag Flak."
    }

    fn lander_caption_start(self) -> &'static str {
        "A/D tilt, Space/W thrusts, S levels, B fires Slag Burn."
    }

    fn viper_caption_start(self) -> &'static str {
        "Mouse or WASD/Arrows move turret, Space/click fires, B activates Slag Pierce."
    }

    fn vortex_caption_start(self) -> &'static str {
        "A/D or mouse orbits rim, Space/click fires, B triggers Slag Beam."
    }

    fn dig_caption_start(self) -> &'static str {
        "WASD/Arrows tunnel, Space/click pumps harpoon, B triggers Slag Drill."
    }

    fn defend_caption_start(self) -> &'static str {
        "A/D thrust, W/S altitude, Space/click fires plasma, B activates Slag Beam."
    }

    fn joust_caption_start(self) -> &'static str {
        "A/D steer, Space/W flaps wings, S dives, B triggers Slag Thermal."
    }

    fn climb_caption_start(self) -> &'static str {
        "A/D run girders, W/S climb ladders, Space jumps barrels, B fires Slag Shield."
    }

    fn blitz_caption_start(self) -> &'static str {
        "WASD/Arrows move and aim, Space/click fires plasma, B triggers Slag Sweep."
    }

    fn slice_caption_start(self) -> &'static str {
        "WASD/Arrows move, Space+direction carves territory, Shift/B activates Slag Shield."
    }

    fn burst_caption_start(self) -> &'static str {
        "A/D or Arrows aim cannon, Space fires orb, B arms Slag Bomb blast."
    }

    fn dash_caption_start(self) -> &'static str {
        "WASD/Arrows dig caverns, push boulders, gather gems; B triggers Slag Blast."
    }

    fn slide_caption_start(self) -> &'static str {
        "WASD/Arrows move, Space kicks or shatters ice blocks, B triggers Slag Melt."
    }

    fn vial_caption_start(self) -> &'static str {
        "A/D move capsule, Space rotates, S soft-drops, W hard-drops, B triggers Slag Sterilize."
    }

    fn raid_caption_start(self) -> &'static str {
        "A/D bank jet, W/S throttle, Space fires plasma, B triggers Slag Napalm."
    }

    fn lode_caption_start(self) -> &'static str {
        "A/D move, W/S climb, Space digs ahead, B triggers Slag Cavity."
    }

    fn rover_caption_start(self) -> &'static str {
        "A/D speed, W/Up jumps craters, Space fires dual plasma, B triggers Slag Turbo."
    }

    fn heli_caption_start(self) -> &'static str {
        "A/D fly, W/S climb or descend, Space fires cannon, B triggers Slag Rotor."
    }

    fn lift_caption_start(self) -> &'static str {
        "A/D move, W/S ride lifts or duck, Space fires pulse, B triggers Slag Drop."
    }

    fn dive_caption_start(self) -> &'static str {
        "A/D swim, W/S surface or dive, Space fires torpedo, B triggers Slag Torpedo."
    }

    fn dome_caption_start(self) -> &'static str {
        "A/D rotate, W/Up thrust, Space fires plasma, B triggers Slag Nova."
    }

    fn fort_caption_start(self) -> &'static str {
        "A/D bank, W/Up climb altitude, Space fires plasma, B triggers Slag Salvo."
    }

    fn disc_caption_start(self) -> &'static str {
        "A/D move deck, Space throws disc, S parries, B triggers Slag Split."
    }

    fn chef_caption_start(self) -> &'static str {
        "A/D walk, W/S ladders, E pepper cloud, B triggers Slag Drop."
    }

    fn serve_caption_start(self) -> &'static str {
        "W/S switch bars, A/D slide, E pours mug, B triggers Slag Pour."
    }

    fn rally_caption_start(self) -> &'static str {
        "WASD drive, E smoke screen, B triggers Slag Turbo."
    }

    fn pipe_caption_start(self) -> &'static str {
        "WASD move cursor, E places pipe, B triggers Slag Cross."
    }

    fn sweep_caption_start(self) -> &'static str {
        "A/D X, Down Y, Space reveal, E flag, B triggers Slag Scan."
    }

    fn push_caption_start(self) -> &'static str {
        "WASD/Arrows push crates, E undo, B triggers Slag Hoist."
    }

    fn flip_caption_start(self) -> &'static str {
        "WASD/Arrows move cursor, Space/E flip cross, B triggers Slag Diag."
    }

    fn lock_caption_start(self) -> &'static str {
        "W/S ring, A/D rotate, Space/E 180 flip, B triggers Slag Shim."
    }

    fn beam_caption_start(self) -> &'static str {
        "WASD/Arrows cursor, Space/E flip mirror, B triggers Slag Focus."
    }

    fn runner_easter_egg_label(self) -> &'static str {
        "SN-04"
    }

    fn optics(self, cvd_safe: bool) -> WorldOptics {
        if cvd_safe {
            WorldOptics {
                primary: [0.90, 0.62, 0.00],
                secondary: [0.34, 0.71, 0.91],
                hazard: [0.80, 0.47, 0.65],
                iso: [0.96, 0.96, 0.98],
                rain: [0.88, 0.74, 0.48],
            }
        } else {
            WorldOptics {
                primary: [1.0, 0.22, 0.14],
                secondary: [1.0, 0.58, 0.12],
                hazard: [0.20, 0.90, 1.0],
                iso: [1.0, 0.84, 0.64],
                rain: [0.96, 0.38, 0.28],
            }
        }
    }
}
