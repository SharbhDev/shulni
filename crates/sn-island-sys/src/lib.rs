//! Minimal `cdylib` C-ABI leaf exporting the `sn-island` WASM compiler studio functions.

use sn_island::CompilerStudio;
use std::ptr;
use std::sync::Mutex;

static STUDIO: Mutex<Option<CompilerStudio>> = Mutex::new(None);

fn with_studio<T>(fallback: T, f: impl FnOnce(&mut CompilerStudio) -> T) -> T {
    match STUDIO.lock() {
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

/// Initialize the singleton compiler studio engine.
// SAFETY: Exports a flat scalar-only C ABI symbol with zero pointer arguments.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn studio_init() -> u32 {
    let engine = CompilerStudio::new();
    match STUDIO.lock() {
        Ok(mut guard) => {
            *guard = Some(engine);
        }
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            *guard = Some(engine);
            STUDIO.clear_poison();
        }
    }
    1
}

/// Return a mutable pointer to the fixed UTF-8 input scratch buffer.
// SAFETY: Pointer stays valid for `studio_in_cap()` bytes until the next `studio_init` call.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn studio_in_ptr() -> *mut u8 {
    with_studio(ptr::null_mut(), |engine| engine.input_mut_ptr())
}

/// Return the capacity of the fixed input scratch buffer in bytes.
// SAFETY: Exports a flat scalar-only C ABI symbol returning a byte length.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn studio_in_cap() -> u32 {
    with_studio(0, |engine| u32::try_from(engine.input_cap()).unwrap_or(0))
}

/// Compile `in_len` bytes from the input buffer into `out_mode`.
// SAFETY: Exports a flat scalar-only C ABI symbol with zero pointer arguments.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn studio_compile(in_len: u32, out_mode: u32) -> u32 {
    with_studio(0, |engine| engine.compile(in_len as usize, out_mode))
}

/// Return a const pointer to the compiled output buffer in WASM linear memory.
// SAFETY: Pointer stays valid until the next `studio_compile` call in single-threaded WASM.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn studio_out_ptr() -> *const u8 {
    with_studio(ptr::null(), |engine| engine.output_ptr())
}

/// Return the byte length of the compiled output buffer.
// SAFETY: Exports a flat scalar-only C ABI symbol returning a byte length.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn studio_out_len() -> u32 {
    with_studio(0, |engine| u32::try_from(engine.output_len()).unwrap_or(0))
}

/// Return a const pointer to the UTF-8 status line in WASM linear memory.
// SAFETY: Pointer stays valid until the next `studio_compile` call in single-threaded WASM.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn studio_status_ptr() -> *const u8 {
    with_studio(ptr::null(), |engine| engine.status_ptr())
}

/// Return the byte length of the UTF-8 status line.
// SAFETY: Exports a flat scalar-only C ABI symbol returning a byte length.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn studio_status_len() -> u32 {
    with_studio(0, |engine| u32::try_from(engine.status_len()).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn reset_studio() {
        let mut guard = match STUDIO.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = None;
        STUDIO.clear_poison();
    }

    #[test]
    fn abi_init_write_compile_and_accessors() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_studio();

        assert_eq!(studio_init(), 1);
        let src = b"pub fn id(x: I64) -> I64 ! {} { x }\n";
        let ptr = studio_in_ptr();
        assert!(!ptr.is_null());
        assert!(studio_in_cap() as usize >= src.len());
        // SAFETY: `ptr` points to `studio_in_cap()` valid writable bytes after `studio_init()`.
        #[allow(unsafe_code)]
        unsafe {
            ptr::copy_nonoverlapping(src.as_ptr(), ptr, src.len());
        }
        assert_eq!(studio_compile(src.len() as u32, 0), 1);
        assert!(!studio_out_ptr().is_null());
        assert!(studio_out_len() > 0);
        assert!(!studio_status_ptr().is_null());
        assert!(studio_status_len() > 0);

        reset_studio();
    }

    #[test]
    fn poisoned_studio_fails_closed_until_reinit() {
        let _serial = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_studio();

        assert_eq!(studio_init(), 1);
        let caught = std::panic::catch_unwind(|| {
            let mut guard = match STUDIO.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            *guard = Some(CompilerStudio::new());
            panic!("simulated panic while holding STUDIO");
        });
        assert!(caught.is_err());
        assert!(STUDIO.is_poisoned());

        assert!(studio_in_ptr().is_null());
        assert_eq!(studio_in_cap(), 0);
        assert_eq!(studio_compile(0, 0), 0);
        assert!(studio_out_ptr().is_null());
        assert_eq!(studio_out_len(), 0);
        assert!(studio_status_ptr().is_null());
        assert_eq!(studio_status_len(), 0);

        assert_eq!(studio_init(), 1);
        assert!(!STUDIO.is_poisoned());
        assert!(!studio_in_ptr().is_null());
        assert!(studio_in_cap() > 0);

        reset_studio();
    }
}
