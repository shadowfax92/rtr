//! Refuses isolated launches on native builds rtr has no evidence for.
//!
//! AGY is isolated through undocumented switches. A build that dropped the
//! credential switch would accept the launch and silently use the keyring
//! sign-in shared by every AGY run, so before any isolated launch the exact
//! file rtr will execute must contain every marker its spec lists. rtr only
//! reads that file, never runs it to check, and fails closed: anything it
//! cannot find or read is refused with a pointer to `rtr bypass`. Details are
//! in docs/design.md.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::config::Tool;
use crate::paths::Paths;
use crate::tool_specs::{NativeHome, ToolSpec};

/// What makes two paths the same build: replacing or updating the executable
/// changes at least one of these, which invalidates a remembered verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct BuildIdentity {
    path: PathBuf,
    len: u64,
    modified_secs: i64,
    modified_nanos: i64,
    inode: u64,
    device: u64,
    /// The markers the verdict covers; a newer RTR with more markers rescans.
    markers: Vec<String>,
}

/// The `verified-builds.json` schema: the last accepted build per tool name.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Verified {
    builds: std::collections::BTreeMap<String, BuildIdentity>,
}

fn store_path(paths: &Paths) -> PathBuf {
    paths.state_file().with_file_name("verified-builds.json")
}

/// Confirm the configured executable supports this tool's isolation switches
/// and return the canonical file the child must be started from.
///
/// Tools selected through documented variables need no evidence and return
/// `None`, so they keep spawning by name. For other tools the returned path is
/// what gets executed: resolving here and spawning by name could let the cwd,
/// `PATH`, or a retargeted symlink start a different file than the one scanned.
pub(crate) fn verify_isolation_support(
    paths: &Paths,
    spec: &ToolSpec,
    tool: &Tool,
    profile_name: &str,
) -> Result<Option<PathBuf>> {
    let NativeHome::RelativeFlag { build_markers, .. } = spec.native_home else {
        return Ok(None);
    };
    let bypass = crate::profiles::bypass_command(spec.name, profile_name);
    let program = tool.command.first().map(String::as_str).unwrap_or_default();
    let Some(executable) = resolve(program) else {
        bail!(
            "{} command {program:?} does not resolve to an executable file, so rtr cannot check that it isolates {}/{profile_name}. Fix [tools.{}].command, or run {}'s default home on purpose: {bypass}",
            spec.name,
            spec.name,
            spec.name,
            spec.name,
        );
    };
    let refuse = |problem: String| -> anyhow::Error {
        anyhow::anyhow!(
            "{} at {} is not a build rtr can isolate: {problem}. rtr will not start {}/{profile_name} isolated, because this build could ignore the profile and use the sign-in shared by every {} launch. To run {}'s default home on purpose: {bypass}",
            spec.name,
            executable.display(),
            spec.name,
            spec.name,
            spec.name,
        )
    };
    let identity = identify(&executable, build_markers)
        .ok_or_else(|| refuse("its metadata cannot be read".into()))?;
    let store = store_path(paths);
    if remembered(&store, spec.name).is_some_and(|known| known == identity) {
        return Ok(Some(executable));
    }
    match scan(&executable, build_markers) {
        Scan::Unreadable => return Err(refuse("it cannot be read".into())),
        Scan::Missing(marker) => return Err(refuse(format!("it does not contain {marker:?}"))),
        Scan::Complete => {}
    }
    // Remembering is an optimization: a failed write only costs another scan.
    let _ = remember(paths, &store, spec.name, identity);
    Ok(Some(executable))
}

/// Find the regular, executable file the child will run, following symlinks so
/// an in-place update behind a stable link is still a new identity. Anything
/// else (not found, `PATH` unset, a directory, a FIFO) is `None`.
fn resolve(program: &str) -> Option<PathBuf> {
    if program.is_empty() {
        return None;
    }
    let direct = Path::new(program);
    let found = if direct.components().count() > 1 {
        direct.to_path_buf()
    } else {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|directory| directory.join(program))
            .find(|candidate| is_executable_file(candidate))?
    };
    if !is_executable_file(&found) {
        return None;
    }
    found.canonicalize().ok()
}

fn is_executable_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

fn identify(executable: &Path, markers: &[&str]) -> Option<BuildIdentity> {
    let metadata = std::fs::metadata(executable).ok()?;
    Some(BuildIdentity {
        path: executable.to_path_buf(),
        len: metadata.len(),
        modified_secs: metadata.mtime(),
        modified_nanos: metadata.mtime_nsec(),
        inode: metadata.ino(),
        device: metadata.dev(),
        markers: markers.iter().map(|marker| marker.to_string()).collect(),
    })
}

enum Scan<'a> {
    Complete,
    Missing(&'a str),
    Unreadable,
}

fn scan<'a>(executable: &Path, markers: &[&'a str]) -> Scan<'a> {
    let Ok(file) = std::fs::File::open(executable) else {
        return Scan::Unreadable;
    };
    // SAFETY: the mapping is read-only and private to this short scan. A
    // concurrent in-place rewrite could change the bytes seen, but it would
    // also change the identity recorded before the scan, so a stale verdict is
    // never matched afterwards.
    let Ok(bytes) = (unsafe { memmap2::Mmap::map(&file) }) else {
        return Scan::Unreadable;
    };
    match markers
        .iter()
        .copied()
        .find(|marker| memchr::memmem::find(&bytes, marker.as_bytes()).is_none())
    {
        Some(marker) => Scan::Missing(marker),
        None => Scan::Complete,
    }
}

fn remembered(store: &Path, tool: &str) -> Option<BuildIdentity> {
    let bytes = std::fs::read(store).ok()?;
    let mut verified: Verified = serde_json::from_slice(&bytes).ok()?;
    verified.builds.remove(tool)
}

fn remember(paths: &Paths, store: &Path, tool: &str, identity: BuildIdentity) -> Result<()> {
    crate::paths::create_private_dir_all(&paths.state_dir)?;
    crate::file_lock::with_exclusive_lock(&crate::file_lock::lock_path(store), || {
        let mut verified: Verified = std::fs::read(store)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        verified.builds.insert(tool.to_string(), identity);
        crate::file_lock::write_private_atomic(store, &serde_json::to_string(&verified)?)
    })
}

/// Fixtures shared by every unit test that needs an AGY build the guard accepts.
#[cfg(test)]
pub(crate) mod test_support {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    /// Write an executable script at `path` with `contents`.
    pub(crate) fn executable(path: &Path, contents: &str) {
        std::fs::write(path, contents).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Write a stand-in `agy` whose text carries every build marker, so the
    /// guard accepts it without anything being executed.
    pub(crate) fn marked_agy_stub(path: &Path) {
        let markers = crate::tool_specs::AGY_BUILD_MARKERS
            .iter()
            .map(|marker| format!("# {marker}\n"))
            .collect::<String>();
        executable(path, &format!("#!/bin/sh\n{markers}"));
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{executable, marked_agy_stub};
    use super::*;
    use crate::tool_specs;

    fn test_paths(root: &Path) -> Paths {
        Paths {
            config_dir: root.join("config"),
            state_dir: root.join("state"),
        }
    }

    fn tool(command: &Path) -> Tool {
        Tool {
            command: vec![command.display().to_string()],
            args: vec![],
            skills_source: None,
            copy: None,
            profiles: Default::default(),
        }
    }

    fn verify(paths: &Paths, command: &Path) -> Result<Option<PathBuf>> {
        verify_isolation_support(paths, &tool_specs::AGY, &tool(command), "work")
    }

    fn set_mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn verified_builds_are_remembered_until_the_executable_changes() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        let agy = temp.path().join("agy");
        marked_agy_stub(&agy);

        let canonical = agy.canonicalize().unwrap();
        assert_eq!(verify(&paths, &agy).unwrap(), Some(canonical.clone()));
        let store = store_path(&paths);
        let known = remembered(&store, "agy").unwrap();
        assert_eq!(known.path, canonical);
        assert_eq!(
            std::fs::metadata(&store).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // A remembered verdict is honoured without reopening the file: an
        // execute-only build would fail a rescan, yet the check still passes.
        set_mode(&agy, 0o111);
        assert_eq!(verify(&paths, &agy).unwrap(), Some(canonical));
        set_mode(&agy, 0o755);

        // A replaced executable is a new identity: the remembered verdict must
        // not carry over to a build that lost one of the switches.
        std::fs::remove_file(&agy).unwrap();
        executable(
            &agy,
            "#!/bin/sh\n# AGY_CLI_FORCE_FILE_TOKEN_STORAGE\n# invalid --app_data_dir %q\n",
        );
        let error = verify(&paths, &agy).unwrap_err().to_string();
        assert!(
            error.contains("Using file-based token storage because %s is set"),
            "{error}"
        );
        assert!(error.contains("rtr bypass agy work"), "{error}");
        assert_eq!(remembered(&store, "agy").unwrap(), known);
    }

    #[test]
    fn executables_without_every_marker_or_unreadable_ones_are_refused() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        let wrapper = temp.path().join("wrapper");
        executable(&wrapper, "#!/bin/sh\nexec agy \"$@\"\n");
        assert!(verify(&paths, &wrapper).is_err());
        let empty = temp.path().join("empty");
        executable(&empty, "");
        assert!(verify(&paths, &empty).is_err());

        // Execute-only with no remembered verdict: the scan cannot read it.
        let sealed = temp.path().join("sealed");
        marked_agy_stub(&sealed);
        set_mode(&sealed, 0o111);
        let error = verify(&paths, &sealed).unwrap_err().to_string();
        assert!(error.contains("cannot be read"), "{error}");
        assert!(!store_path(&paths).exists());

        // Tools selected through documented variables are never scanned and
        // keep spawning by name.
        assert_eq!(
            verify_isolation_support(&paths, &tool_specs::CODEX, &tool(&wrapper), "work").unwrap(),
            None
        );
    }

    #[test]
    fn commands_that_do_not_resolve_to_an_executable_file_are_refused() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        let not_executable = temp.path().join("plain");
        std::fs::write(&not_executable, "").unwrap();
        let fifo = temp.path().join("fifo");
        let fifo_c = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: mkfifo only reads the NUL-terminated path for this call.
        assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o755) }, 0);
        for command in [
            temp.path().join("not-installed"),
            temp.path().to_path_buf(),
            not_executable,
            fifo,
        ] {
            let error = verify(&paths, &command).unwrap_err().to_string();
            assert!(
                error.contains("does not resolve to an executable file"),
                "{command:?}: {error}"
            );
            assert!(error.contains("rtr bypass agy work"), "{error}");
        }
        let empty_command = Tool {
            command: vec![],
            ..tool(temp.path())
        };
        assert!(
            verify_isolation_support(&paths, &tool_specs::AGY, &empty_command, "work").is_err()
        );
    }
}
