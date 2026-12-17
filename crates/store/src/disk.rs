//! Small helpers around files.

use core_foundation::base::{CFType, TCFType};
use core_foundation::error::CFErrorRef;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_foundation::url::{CFURL, CFURLRef};
use std::ffi::{CString, c_void};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// What people say is nobody else's business, so other accounts on this Mac cannot look inside.
pub fn private_dir(dir: &Path) -> io::Result<()> {
    if !dir.is_dir() {
        fs::create_dir_all(dir)?;
        fs::set_permissions(dir, Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.create(true).mode(0o600);
    options
}

/// The name a file has while it is being written.
pub fn unfinished(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    path.with_file_name(name)
}

/// Puts a whole new file in the place of the old one. A crash leaves either the old or the new one, never half of it.
/// `safe` also waits until the disk has it, which a power cut survives.
pub fn replace(path: &Path, content: &[u8], safe: bool) -> io::Result<()> {
    let new = unfinished(path);
    let written = private_file().write(true).truncate(true).open(&new).and_then(|mut file| {
        file.write_all(content)?;
        if safe { file.sync_all() } else { Ok(()) }
    });
    if let Err(e) = written.and_then(|()| fs::rename(&new, path)) {
        let _ = fs::remove_file(&new);
        return Err(e);
    }
    if safe && let Some(dir) = path.parent() {
        // The new name itself also has to reach the disk.
        let _ = File::open(dir).and_then(|dir| dir.sync_all());
    }
    Ok(())
}

/// Removing what is not there is fine.
pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// What can be written here right now. Counts what macOS clears by itself when room is needed, like Finder does.
pub fn free_bytes(dir: &Path) -> u64 {
    // The folder may not exist yet.
    let Some(dir) = dir.ancestors().find(|d| d.is_dir()) else { return 0 };
    plainly_free(dir).max(free_with_purgeable(dir).unwrap_or(0))
}

fn plainly_free(dir: &Path) -> u64 {
    let Ok(path) = CString::new(dir.as_os_str().as_bytes()) else { return 0 };
    let mut info: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut info) } != 0 {
        return 0;
    }
    info.f_bavail as u64 * info.f_frsize
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFURLVolumeAvailableCapacityForImportantUsageKey: CFStringRef;
    fn CFURLCopyResourcePropertyForKey(url: CFURLRef, key: CFStringRef, value: *mut c_void, error: *mut CFErrorRef) -> u8;
}

fn free_with_purgeable(dir: &Path) -> Option<u64> {
    let url = CFURL::from_path(dir, true)?;
    let mut value: *const c_void = std::ptr::null();
    // Copy rule: the number is ours and `wrap_under_create_rule` gives it back.
    let number = unsafe {
        let key = CFString::wrap_under_get_rule(kCFURLVolumeAvailableCapacityForImportantUsageKey);
        let ok = CFURLCopyResourcePropertyForKey(url.as_concrete_TypeRef(), key.as_concrete_TypeRef(), (&raw mut value).cast(), std::ptr::null_mut());
        (ok != 0 && !value.is_null()).then(|| CFType::wrap_under_create_rule(value))?
    };
    u64::try_from(number.downcast::<CFNumber>()?.to_i64()?).ok()
}

#[cfg(test)]
pub fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("speakup-store-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_free_space_also_for_a_folder_to_come() {
        let here = free_bytes(&std::env::temp_dir());
        assert!(here > 100_000_000, "{here}");
        let later = free_bytes(&std::env::temp_dir().join("not/there/yet"));
        assert!(later.abs_diff(here) < 2_000_000_000);
        assert!(free_with_purgeable(&std::env::temp_dir()).is_some());
    }

    #[test]
    fn replaces_whole_files_only_for_this_user() {
        let dir = test_dir("replace");
        let path = dir.join("a.json");
        replace(&path, b"long first text", true).unwrap();
        replace(&path, b"second", false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!unfinished(&path).exists());
        assert!(replace(&dir.join("no/such/folder"), b"x", true).is_err());
    }
}
