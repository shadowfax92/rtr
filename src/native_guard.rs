//! Refuses isolated launches on native builds RTR has no evidence for.
//!
//! AGY is isolated through switches that its help and documentation do not
//! mention. A build that dropped the credential switch would accept the same
//! launch, ignore the variable, and silently use the one keyring sign-in shared
//! by every AGY run under this OS login. Nothing visible would change, and a
//! token file left by an older build would hide it.
//!
//! So before any isolated launch, the executable named by the tool's `command`
//! must contain every marker its spec lists: the variable name, the log line
//! that reports its effect, and the home flag's validation message. This is
//! static evidence only: RTR reads the file and never runs it, so a rejected or
//! unknown build cannot touch a sign-in. Verdicts are remembered per file
//! identity, so each build is scanned once.
//!
//! The check fails closed. A wrapper script, an unreadable file, or a build
//! without the markers is rejected with a pointer to `rtr bypass`, which stays
//! the explicit way to run the native default home.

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

#[derive(Debug, Default, Serialize, Deserialize)]
struct Verified {
    builds: std::collections::BTreeMap<String, BuildIdentity>,
}

fn store_path(paths: &Paths) -> PathBuf {
    paths.state_file().with_file_name("verified-builds.json")
}

/// Confirm the configured executable supports this tool's isolation switches.
///
/// Tools selected through documented variables need no evidence. An executable
/// that cannot be found is left to the normal spawn error: nothing runs, so
/// nothing unverified can use a shared sign-in.
pub(crate) fn verify_isolation_support(
    paths: &Paths,
    spec: &ToolSpec,
    tool: &Tool,
    profile_name: &str,
) -> Result<()> {
    let NativeHome::RelativeFlag { build_markers, .. } = spec.native_home else {
        return Ok(());
    };
    let Some(executable) = tool.command.first().and_then(|name| resolve(name)) else {
        return Ok(());
    };
    let Some(identity) = identify(&executable, build_markers) else {
        return Ok(());
    };
    let store = store_path(paths);
    if remembered(&store, spec.name).is_some_and(|known| known == identity) {
        return Ok(());
    }
    if let Some(missing) = first_missing_marker(&executable, build_markers) {
        bail!(
            "{} at {} is not a build rtr can isolate: it does not contain {missing:?}. rtr will not start {}/{profile_name} isolated, because this build could ignore the profile and use the sign-in shared by every {} launch. To run {}'s default home on purpose: rtr bypass {} {}",
            spec.name,
            executable.display(),
            spec.name,
            spec.name,
            spec.name,
            spec.name,
            crate::profiles::management_profile_argument(profile_name)
        );
    }
    // Remembering is an optimization: a failed write only costs another scan.
    let _ = remember(paths, &store, spec.name, identity);
    Ok(())
}

/// Find the file the child process would execute, following symlinks so an
/// in-place update behind a stable link is still a new identity.
fn resolve(program: &str) -> Option<PathBuf> {
    let direct = Path::new(program);
    let found = if direct.components().count() > 1 {
        direct.to_path_buf()
    } else {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|directory| directory.join(program))
            .find(|candidate| is_executable_file(candidate))?
    };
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

/// Return the first marker the executable lacks, or `None` when all are present.
/// An unreadable or empty file lacks every marker.
fn first_missing_marker<'a>(executable: &Path, markers: &[&'a str]) -> Option<&'a str> {
    let first = markers.first().copied();
    let Ok(file) = std::fs::File::open(executable) else {
        return first;
    };
    // SAFETY: the mapping is read-only and private to this short scan. A
    // concurrent in-place rewrite could change the bytes seen, but it would
    // also change the identity recorded before the scan, so a stale verdict is
    // never matched afterwards.
    let Ok(bytes) = (unsafe { memmap2::Mmap::map(&file) }) else {
        return first;
    };
    markers
        .iter()
        .copied()
        .find(|marker| memchr::memmem::find(&bytes, marker.as_bytes()).is_none())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_specs;

    fn test_paths(root: &Path) -> Paths {
        Paths {
            config_dir: root.join("config"),
            state_dir: root.join("state"),
        }
    }

    fn executable(path: &Path, contents: &str) {
        std::fs::write(path, contents).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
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

    fn markers() -> String {
        tool_specs::AGY_BUILD_MARKERS.join("\n")
    }

    #[test]
    fn verified_builds_are_remembered_until_the_executable_changes() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        let agy = temp.path().join("agy");
        executable(&agy, &format!("#!/bin/sh\n# {}\n", markers()));

        verify_isolation_support(&paths, &tool_specs::AGY, &tool(&agy), "work").unwrap();
        let store = store_path(&paths);
        let known = remembered(&store, "agy").unwrap();
        assert_eq!(known.path, agy.canonicalize().unwrap());
        assert_eq!(
            std::fs::metadata(&store).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // A replaced executable is a new identity: the remembered verdict must
        // not carry over to a build that lost one of the switches.
        std::fs::remove_file(&agy).unwrap();
        executable(
            &agy,
            "#!/bin/sh\n# AGY_CLI_FORCE_FILE_TOKEN_STORAGE\n# invalid --app_data_dir %q\n",
        );
        let error = verify_isolation_support(&paths, &tool_specs::AGY, &tool(&agy), "work")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("Using file-based token storage because %s is set"),
            "{error}"
        );
        assert!(error.contains("rtr bypass agy work"), "{error}");
        assert_eq!(remembered(&store, "agy").unwrap(), known);
    }

    #[test]
    fn wrappers_and_unreadable_builds_fail_closed_while_missing_ones_reach_spawn() {
        let temp = tempfile::tempdir().unwrap();
        let paths = test_paths(temp.path());
        let wrapper = temp.path().join("wrapper");
        executable(&wrapper, "#!/bin/sh\nexec agy \"$@\"\n");
        assert!(
            verify_isolation_support(&paths, &tool_specs::AGY, &tool(&wrapper), "work").is_err()
        );
        let empty = temp.path().join("empty");
        executable(&empty, "");
        assert!(verify_isolation_support(&paths, &tool_specs::AGY, &tool(&empty), "work").is_err());
        assert!(!store_path(&paths).exists());

        let missing = temp.path().join("not-installed");
        verify_isolation_support(&paths, &tool_specs::AGY, &tool(&missing), "work").unwrap();
        // Tools selected through documented variables are never scanned.
        verify_isolation_support(&paths, &tool_specs::CODEX, &tool(&wrapper), "work").unwrap();
    }
}
