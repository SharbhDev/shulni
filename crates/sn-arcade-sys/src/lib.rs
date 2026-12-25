//! Minimal `cdylib` C-ABI leaf exporting the 6 `sn-arcade` WASM functions.

use sn_arcade::ArcadeEngine;
use sn_arcade::protocol::{RC_OK, RC_UNINIT};
use std::ptr;
use std::sync::Mutex;

static ENGINE: Mutex<Option<ArcadeEngine>> = Mutex::new(None);

fn with_engine<T>(fallback: T, f: impl FnOnce(&mut ArcadeEngine) -> T) -> T {
    match ENGINE.lock() {
        Ok(mut guard) => match guard.as_mut() {
            Some(engine) => f(engine),
            None => fallback,
        },
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            *guard = None;
            fallback
        }
    }
}

/// Initialize the singleton arcade engine for `game_id`.
// SAFETY: Exports a flat scalar-only C ABI symbol with zero pointer arguments.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn arcade_init(
    game_id: u32,
    utc_day: u32,
    width: u32,
    height: u32,
    flags: u32,
) -> u32 {
    let engine = match ArcadeEngine::new(game_id, utc_day, width, height, flags) {
        Ok(e) => e,
        Err(rc) => return rc,
    };
    match ENGINE.lock() {
        Ok(mut guard) => {
            *guard = Some(engine);
        }
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            *guard = Some(engine);
            ENGINE.clear_poison();
        }
    }
    RC_OK
}

/// Resize the active viewport.
// SAFETY: Exports a flat scalar-only C ABI symbol with zero pointer arguments.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn arcade_resize(width: u32, height: u32) -> u32 {
    with_engine(RC_UNINIT, |engine| engine.resize(width, height))
}

/// Advance simulation by `dt_us` microseconds.
// SAFETY: Exports a flat scalar-only C ABI symbol with zero pointer arguments.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn arcade_tick(dt_us: u32) -> u32 {
    with_engine(RC_UNINIT, |engine| engine.tick(dt_us))
}

/// Encode the current frame command buffer and return its byte length or error code.
// SAFETY: Exports a flat scalar-only C ABI symbol returning a status/length value.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn arcade_render() -> u32 {
    with_engine(RC_UNINIT, |engine| engine.render().unwrap_or_else(|rc| rc))
}

/// Return a const pointer to the command buffer in WASM linear memory.
// SAFETY: Pointer stays valid until the next `arcade_render` call in single-threaded WASM.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn arcade_cmd_ptr() -> *const u8 {
    with_engine(ptr::null(), |engine| engine.cmd_ptr())
}

/// Return a mutable pointer to the fixed 64-byte input buffer in WASM linear memory.
// SAFETY: Pointer targets the fixed-size input array owned by the initialized engine.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn arcade_input_ptr() -> *mut u8 {
    with_engine(ptr::null_mut(), |engine| engine.input_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sn_arcade::protocol::{
        GAME_ID_ARENA, GAME_ID_CAS, GAME_ID_EFFECTS, GAME_ID_FFI, GAME_ID_PQC, GAME_ID_SECRETS,
        RC_INVALID_GAME,
    };

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn reset_engine() {
        let mut guard = match ENGINE.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = None;
        ENGINE.clear_poison();
    }

    #[test]
    fn abi_rejects_invalid_game_and_initializes_all_six_games() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_engine();

        assert_eq!(arcade_init(0, 20_000, 640, 480, 0), RC_INVALID_GAME);
        assert_eq!(arcade_init(7, 20_000, 640, 480, 0), RC_INVALID_GAME);
        assert_eq!(arcade_init(99, 20_000, 640, 480, 0), RC_INVALID_GAME);
        for game_id in [
            GAME_ID_EFFECTS,
            GAME_ID_ARENA,
            GAME_ID_SECRETS,
            GAME_ID_CAS,
            GAME_ID_FFI,
            GAME_ID_PQC,
        ] {
            assert_eq!(arcade_init(game_id, 20_000, 640, 480, 0), RC_OK);
            assert_eq!(arcade_resize(960, 540), RC_OK);
            assert_eq!(arcade_tick(16_667), RC_OK);
            assert!(arcade_render() >= 32);
            assert!(!arcade_cmd_ptr().is_null());
            assert!(!arcade_input_ptr().is_null());
        }

        reset_engine();
    }

    #[test]
    fn poisoned_engine_fails_closed_until_valid_reinit() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_engine();

        assert_eq!(arcade_init(GAME_ID_EFFECTS, 20_000, 640, 480, 0), RC_OK);
        let caught = std::panic::catch_unwind(|| {
            let mut guard = match ENGINE.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            *guard = ArcadeEngine::new(GAME_ID_EFFECTS, 20_000, 640, 480, 0).ok();
            panic!("simulated panic while holding ENGINE");
        });
        assert!(caught.is_err());
        assert!(ENGINE.is_poisoned());

        assert_eq!(arcade_resize(800, 600), RC_UNINIT);
        assert_eq!(arcade_tick(16_667), RC_UNINIT);
        assert_eq!(arcade_render(), RC_UNINIT);
        assert!(arcade_cmd_ptr().is_null());
        assert!(arcade_input_ptr().is_null());

        assert_eq!(arcade_init(99, 20_000, 640, 480, 0), RC_INVALID_GAME);
        assert_eq!(arcade_tick(16_667), RC_UNINIT);

        assert_eq!(arcade_init(GAME_ID_EFFECTS, 20_000, 640, 480, 0), RC_OK);
        assert!(!ENGINE.is_poisoned());
        assert_eq!(arcade_tick(16_667), RC_OK);
        assert!(arcade_render() >= 32);

        reset_engine();
    }
}
