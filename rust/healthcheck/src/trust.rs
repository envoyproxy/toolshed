//! The config names every target the prober may touch, so a caller who can
//! write it can aim the prober anywhere. Refuse configs the caller controls.

use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

/// Open `path`, refusing it when the calling (non-root) user owns it or is
/// permitted to write it.
///
/// Everything is checked on the returned descriptor, so what is read is what
/// was verified even if `path` is repointed in the meantime.
///
/// A read-only mount is not taken as proof that the file cannot change: the
/// same file may be reachable, writable, by another path.
pub fn open(path: &Path) -> Result<File, String> {
    // SAFETY: none of these have preconditions.
    let (euid, uid, egid, gid) = unsafe {
        (
            libc::geteuid(),
            libc::getuid(),
            libc::getegid(),
            libc::getgid(),
        )
    };
    // Run with more privilege than its caller has, none of the checks
    // below would be of the caller. It is not written to be run so.
    if euid != uid || egid != gid {
        return Err("refusing to run set-user-ID or set-group-ID".to_string());
    }
    let file = open_file(path)?;
    if euid == 0 {
        return Ok(file);
    }
    // A filesystem that is a program of the caller's says whatever that
    // program has it say: who owns a file, who may write it, what is in it.
    if filesystem_of(&file).map_err(|e| e.to_string())? == FUSE_SUPER_MAGIC {
        return Err("refusing a file of a FUSE filesystem".to_string());
    }
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if meta.uid() == euid {
        return Err("refusing config owned by the calling user".to_string());
    }
    let cannot_tell = |e: io::Error| format!("cannot tell who may write it: {e}");
    let by_mode = writable_by_mode(
        meta.mode(),
        in_group(meta.gid()).map_err(cannot_tell)?,
        has_acl(&file).map_err(cannot_tell)?,
    );
    let by_kernel = by_kernel(&file).map_err(cannot_tell)?;
    if meta.mode() & 0o002 != 0 {
        return Err("refusing config writable by anyone".to_string());
    }
    if by_mode || by_kernel {
        return Err("refusing config writable by the calling user".to_string());
    }
    Ok(file)
}

/// Whether the permission bits of a file are reason to refuse it from a
/// caller who does not own it: anyone may write it, or its group may and
/// the caller is in it.
///
/// A file anyone may write is refused whoever asks, as it is by the likes
/// of sudo and ssh, and even where an ACL happens to keep this caller from
/// writing it: what it says is then whatever the last of everyone else to
/// write it wanted it to say.
///
/// On a file with an ACL the group bits are not the group's permission but
/// the most any entry of the ACL may grant, so they say nothing of the
/// caller, and the kernel is left to answer for them.
fn writable_by_mode(mode: u32, in_group: bool, has_acl: bool) -> bool {
    mode & 0o002 != 0 || (mode & 0o020 != 0 && in_group && !has_acl)
}

/// Open `path` if it is a regular file, and without opening it if it is
/// anything else: opening a FIFO waits for its other end, and a device does
/// whatever its driver does when it is opened.
pub fn open_file(path: &Path) -> Result<File, String> {
    // First only as a handle on whatever is there, which opens nothing: to
    // open a device is to have its driver do whatever it does when opened,
    // and what is there has to be seen to be a file before that.
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_PATH)
        .open(path)
        .map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("not a regular file".to_string());
    }
    // The files of /proc are regular files that belong to root, and some
    // of them say what a process of anyone's has chosen for them to say.
    if filesystem_of(&file).map_err(|e| e.to_string())? == PROC_SUPER_MAGIC {
        return Err("refusing a file of /proc".to_string());
    }
    // Then for reading, by way of the handle, so that it is the file that
    // was looked at and not whatever the path may lead to by now.
    File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(format!("/proc/self/fd/{}", file.as_raw_fd()))
        .map_err(|e| e.to_string())
}

const FUSE_SUPER_MAGIC: i64 = 0x6573_5546;
const PROC_SUPER_MAGIC: i64 = 0x9fa0;

/// The kind of filesystem `file` is on.
// The type of it is not the same for every C library.
#[allow(clippy::unnecessary_cast)]
fn filesystem_of(file: &File) -> io::Result<i64> {
    // SAFETY: zeroed statfs is a valid out-param for an open descriptor.
    let mut filesystem: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatfs(file.as_raw_fd(), &mut filesystem) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(filesystem.f_type as i64)
}

/// Whether the caller's effective or supplementary groups include `gid`.
pub(crate) fn in_group(gid: u32) -> io::Result<bool> {
    // SAFETY: getegid has no preconditions.
    if unsafe { libc::getegid() } == gid {
        return Ok(true);
    }
    // SAFETY: a zero size asks only for the number of groups.
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    if count < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut groups = vec![0 as libc::gid_t; count as usize];
    // SAFETY: groups has room for `count` entries.
    let count = unsafe { libc::getgroups(count, groups.as_mut_ptr()) };
    if count < 0 {
        return Err(io::Error::last_os_error());
    }
    groups.truncate(count as usize);
    Ok(groups.contains(&gid))
}

/// Whether the kernel would let the caller write the open file. Unlike the
/// mode bits this accounts for ACLs. Where it cannot say (on a read-only
/// mount, or where the question itself is not permitted) a file that has an
/// ACL at all is treated as writable.
fn by_kernel(file: &File) -> io::Result<bool> {
    let link = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd()))
        .expect("path has no interior NUL");
    // Asked of the caller's real ids, with no flags. Asked of its effective
    // ids (`AT_EACCESS`), the C library answers for itself where the kernel
    // has no `faccessat2`, from the permission bits alone and so without
    // regard to ACLs. With no flags what it falls back to is the kernel's
    // older call, which does regard them. The real and effective ids are
    // the same here: the caller is refused above when they are not.
    // SAFETY: link is a valid NUL-terminated string for the whole call.
    let result = unsafe { libc::faccessat(libc::AT_FDCWD, link.as_ptr(), libc::W_OK, 0) };
    if result == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::EACCES | libc::ETXTBSY) => Ok(false),
        Some(libc::EROFS | libc::EPERM | libc::ENOSYS) => has_acl(file),
        // Anything else (eg no /proc) leaves the question unanswered.
        _ => Err(error),
    }
}

fn has_acl(file: &File) -> io::Result<bool> {
    // SAFETY: the name is NUL-terminated, and a zero size asks only for the
    // length of the value.
    let size = unsafe {
        libc::fgetxattr(
            file.as_raw_fd(),
            c"system.posix_acl_access".as_ptr(),
            std::ptr::null_mut(),
            0,
        )
    };
    if size >= 0 {
        return Ok(size > 0);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENODATA | libc::ENOTSUP) => Ok(false),
        _ => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::TempDir;

    fn is_root() -> bool {
        // SAFETY: geteuid has no preconditions.
        unsafe { libc::geteuid() == 0 }
    }

    #[test]
    fn accepts_a_file_the_caller_cannot_change() {
        // Owned by root and not writable by anyone else.
        assert!(open(Path::new("/etc/passwd")).is_ok());
        assert!(open(Path::new("/etc/hostname")).is_ok() || !Path::new("/etc/hostname").exists());
    }

    #[test]
    fn refuses_a_file_of_proc() {
        // Root's, a regular file, and not writable: and yet not to be
        // trusted, as some of what is there is written by whoever likes.
        for path in ["/proc/version", "/proc/self/cmdline"] {
            assert_eq!(
                open_file(Path::new(path)).unwrap_err(),
                "refusing a file of /proc"
            );
            assert_eq!(
                open(Path::new(path)).unwrap_err(),
                "refusing a file of /proc"
            );
        }
    }

    #[test]
    fn refuses_a_file_the_caller_owns() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config");
        // Read-only to its owner is still the owner's to change.
        for mode in [0o644, 0o444] {
            std::fs::write(&path, "checks: {}").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            match open(&path) {
                Ok(_) => assert!(is_root(), "mode {mode:o}"),
                Err(e) => assert!(e.contains("owned by"), "mode {mode:o}: {e}"),
            }
            std::fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    fn reads_the_permission_bits_as_they_apply() {
        // Anyone may write it: refused whatever else, an ACL that keeps
        // this caller from doing so included.
        assert!(writable_by_mode(0o646, false, false));
        assert!(writable_by_mode(0o646, false, true));
        // Its group may, and the caller is or is not in it.
        assert!(writable_by_mode(0o664, true, false));
        assert!(!writable_by_mode(0o664, false, false));
        assert!(!writable_by_mode(0o644, true, false));
        // With an ACL the group bits are its mask: `group::r--` and
        // `mask::rw-` show as 0664, and the group still may not write.
        assert!(!writable_by_mode(0o664, true, true));
    }

    #[test]
    fn knows_the_callers_groups() {
        // SAFETY: getegid has no preconditions.
        assert!(in_group(unsafe { libc::getegid() }).unwrap());
        assert!(!in_group(u32::MAX - 7).unwrap());
    }

    #[test]
    fn a_file_without_an_acl_has_none() {
        assert!(!has_acl(&File::open("/proc/version").unwrap()).unwrap());
        assert!(!has_acl(&File::open("/etc/passwd").unwrap()).unwrap());
    }

    #[test]
    fn opens_only_a_regular_file_and_never_waits() {
        let dir = TempDir::new().unwrap();
        let fifo = dir.path().join("fifo");
        let cpath = CString::new(fifo.to_str().unwrap()).unwrap();
        // SAFETY: cpath is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(cpath.as_ptr(), 0o600) }, 0);
        // Nothing has the other end open: a plain open would wait for it.
        let started = std::time::Instant::now();
        assert_eq!(open_file(&fifo).unwrap_err(), "not a regular file");
        assert_eq!(open(&fifo).unwrap_err(), "not a regular file");
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(open_file(dir.path()).unwrap_err(), "not a regular file");
        // Devices are not opened to find out that they are devices.
        for device in ["/dev/null", "/dev/zero", "/dev/tty"] {
            if Path::new(device).exists() {
                assert_eq!(
                    open_file(Path::new(device)).unwrap_err(),
                    "not a regular file"
                );
            }
        }
        // What is opened can be read, and is what was there.
        let file = dir.path().join("file");
        std::fs::write(&file, "contents").unwrap();
        let mut read = String::new();
        io::Read::read_to_string(&mut open_file(&file).unwrap(), &mut read).unwrap();
        assert_eq!(read, "contents");
        // A file that may not be read is refused when it comes to that.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(open_file(&file).is_err(), !is_root());
        assert!(open_file(Path::new("/etc/passwd")).is_ok());
    }

    #[test]
    fn reports_a_missing_file() {
        assert!(open(Path::new("/nonexistent/healthcheck.yaml")).is_err());
    }
}
