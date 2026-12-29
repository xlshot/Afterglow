//! Locks the saved sign-in with Windows' own data protection: only the same person on the same PC can open it.
#[cfg(windows)]
mod windows {
    #[repr(C)]
    struct Blob { len: u32, data: *mut u8 }
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(from: *const Blob, name: *const u16, salt: *const Blob, a: *const (), b: *const (), flags: u32, to: *mut Blob) -> i32;
        fn CryptUnprotectData(from: *const Blob, name: *mut *mut u16, salt: *const Blob, a: *const (), b: *const (), flags: u32, to: *mut Blob) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" { fn LocalFree(p: *mut u8) -> *mut u8; }
    /// Fail rather than ask the person anything.
    const QUIET: u32 = 1;

    pub fn turn(data: &[u8], lock: bool) -> Option<Vec<u8>> {
        use std::ptr::{null, null_mut};
        // Windows only reads from it.
        let from = Blob { len: data.len().try_into().ok()?, data: data.as_ptr().cast_mut() };
        let mut to = Blob { len: 0, data: null_mut() };
        unsafe {
            let done = if lock { CryptProtectData(&from, null(), null(), null(), null(), QUIET, &mut to) } else { CryptUnprotectData(&from, null_mut(), null(), null(), null(), QUIET, &mut to) };
            if done == 0 || to.data.is_null() { return None; }
            let out = std::slice::from_raw_parts(to.data, to.len as usize).to_vec();
            LocalFree(to.data);
            Some(out)
        }
    }
}

#[cfg(windows)]
pub fn lock(data: &[u8]) -> Option<Vec<u8>> { windows::turn(data, true) }
#[cfg(windows)]
pub fn unlock(data: &[u8]) -> Option<Vec<u8>> { windows::turn(data, false) }
/// Elsewhere the file is only readable by its owner.
#[cfg(not(windows))]
pub fn lock(data: &[u8]) -> Option<Vec<u8>> { Some(data.to_vec()) }
#[cfg(not(windows))]
pub fn unlock(data: &[u8]) -> Option<Vec<u8>> { Some(data.to_vec()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_locked_opens_again() {
        let kept = lock(b"a sign-in").unwrap();
        assert_eq!(unlock(&kept).unwrap(), b"a sign-in");
        #[cfg(windows)]
        {
            assert!(!kept.windows(4).any(|w| w == b"sign"));
            assert!(unlock(b"not locked by Windows").is_none());
        }
    }
}
