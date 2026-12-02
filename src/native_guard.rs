//! Refuses isolated launches on native builds rtr has not verified.
//!
//! AGY is isolated through undocumented switches. A build that changed or
//! dropped them could accept the launch and silently use the keyring sign-in
//! shared by every AGY run. So before every isolated launch, rtr hashes the
//! exact file it is about to execute and requires that SHA-256 to match a
//! build whose behaviour was checked in a sandbox (`verified_builds` in the
//! tool's spec). There is no cache: nothing is remembered, so nothing can go
//! stale. rtr never runs the file to check it and fails closed: anything it
//! cannot find, read, or match is refused with a pointer to `rtr bypass`.
//!
//! The same canonical path is hashed and then executed, but its contents could
//! be replaced in the milliseconds between (for example by an AGY self-update).
//! macOS has no `fexecve` to close that window; anyone who can write that file
//! already controls the user's agy, and the next launch is refused.

use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use sha2::{Digest, Sha256};

use crate::config::Tool;
use crate::tool_specs::{NativeHome, ToolSpec, VerifiedBuild};

/// Confirm the configured executable is a verified build and return the
/// canonical file the child must be started from.
///
/// Tools selected through documented variables need no evidence and return
/// `None`, so they keep spawning by name. For other tools the returned path is
/// what gets executed: resolving here and spawning by name could let the cwd,
/// `PATH`, or a retargeted symlink start a different file than the one hashed.
pub(crate) fn verify_isolation_support(
    spec: &ToolSpec,
    tool: &Tool,
    profile_name: &str,
) -> Result<Option<PathBuf>> {
    let NativeHome::RelativeFlag {
        verified_builds, ..
    } = spec.native_home
    else {
        return Ok(None);
    };
    #[allow(unused_mut)]
    let mut extra = Vec::new();
    #[cfg(all(feature = "fixture-builds", not(test)))]
    extra.extend(fixture_digest());
    #[cfg(test)]
    extra.extend(test_support::accepted_digests());
    verify_against(spec, tool, profile_name, verified_builds, &extra).map(Some)
}

// Release-profile builds can pick up the feature through the self
// dev-dependency (`cargo test --release`, `--all-targets`, `--all-features`).
// Refuse to compile them so the hook can never reach a release binary.
#[cfg(all(feature = "fixture-builds", not(debug_assertions)))]
compile_error!(
    "the `fixture-builds` feature is for debug test builds only and must never be in a release binary: it lets RTR_FIXTURE_BUILD_SHA256 approve any executable"
);

/// Test-only: one extra accepted digest, read from `RTR_FIXTURE_BUILD_SHA256`.
///
/// The `fixture-builds` feature exists so integration tests can name a stub
/// executable as a verified build. Cargo enables it for test builds through
/// rtr's self dev-dependency. A shipped binary must never be built with it:
/// the variable would let anyone approve any executable. Unit tests never read
/// it; they accept only what they register through `test_support`.
#[cfg(all(feature = "fixture-builds", not(test)))]
fn fixture_digest() -> Option<String> {
    std::env::var("RTR_FIXTURE_BUILD_SHA256")
        .ok()
        .filter(|digest| !digest.is_empty())
}

/// The guard's decision with the allowed digests passed in, so unit tests can
/// exercise it without touching the process environment.
fn verify_against(
    spec: &ToolSpec,
    tool: &Tool,
    profile_name: &str,
    verified_builds: &[VerifiedBuild],
    extra_digests: &[String],
) -> Result<PathBuf> {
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
    let supported = verified_builds
        .iter()
        .map(|build| build.label)
        .collect::<Vec<_>>()
        .join(", ");
    let consequence = format!(
        "rtr will not start {}/{profile_name} isolated, because an unverified build could use the sign-in shared by every {} launch. To run {}'s default home on purpose: {bypass}",
        spec.name, spec.name, spec.name
    );
    let Ok(digest) = sha256_file(&executable) else {
        bail!(
            "{} at {} cannot be read, so rtr cannot check that it is a verified build (supported: {supported}). {consequence}",
            spec.name,
            executable.display(),
        );
    };
    let accepted = verified_builds.iter().any(|build| build.sha256 == digest)
        || extra_digests.contains(&digest);
    if !accepted {
        bail!(
            "{} at {} (sha256 {}) is not a verified build (supported: {supported}). {consequence}. To verify a new build, see docs/usage.md#agy-profiles.",
            spec.name,
            executable.display(),
            &digest[..12],
        );
    }
    Ok(executable)
}

/// Find the regular, executable file the child will run, following symlinks.
/// Anything else (not found, `PATH` unset, a directory, a FIFO) is `None`.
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

/// Lowercase hex SHA-256 of the whole file, streamed in large reads.
fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Fixtures shared by every unit test that needs an AGY build the guard accepts.
#[cfg(test)]
pub(crate) mod test_support {
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    thread_local! {
        /// Digests accepted for the current test thread only, so concurrent
        /// tests never see each other's stubs and no process state changes.
        static ACCEPTED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn accepted_digests() -> Vec<String> {
        ACCEPTED.with(|accepted| accepted.borrow().clone())
    }

    /// Write an executable script at `path` with `contents`.
    pub(crate) fn executable(path: &Path, contents: &str) {
        std::fs::write(path, contents).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Write a stand-in `agy` and accept its exact content for this thread.
    pub(crate) fn accepted_agy_stub(path: &Path) {
        executable(path, "#!/bin/sh\nexit 0\n");
        let digest = super::sha256_file(path).unwrap();
        ACCEPTED.with(|accepted| accepted.borrow_mut().push(digest));
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::executable;
    use super::*;
    use crate::tool_specs;

    fn tool(command: &Path) -> Tool {
        Tool {
            command: vec![command.display().to_string()],
            args: vec![],
            skills_source: None,
            copy: None,
            profiles: Default::default(),
        }
    }

    const LABEL: &str = "Fixture 1.0 (test)";

    /// Run the guard with `digest` as the only verified AGY build.
    fn verify(command: &Path, digest: &str) -> Result<PathBuf> {
        // `VerifiedBuild` holds static strings, as the compiled-in list does.
        let digest: &'static str = Box::leak(digest.to_string().into_boxed_str());
        let builds = [VerifiedBuild {
            sha256: digest,
            label: LABEL,
        }];
        verify_against(&tool_specs::AGY, &tool(command), "work", &builds, &[])
    }

    fn set_mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn digest_is_lowercase_hex_sha256_of_the_whole_file() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("abc");
        std::fs::write(&file, "abc").unwrap();
        assert_eq!(
            sha256_file(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn only_the_exact_verified_content_is_accepted() {
        let temp = tempfile::tempdir().unwrap();
        let agy = temp.path().join("agy");
        executable(&agy, "#!/bin/sh\nexit 0\n");
        let digest = sha256_file(&agy).unwrap();

        assert_eq!(verify(&agy, &digest).unwrap(), agy.canonicalize().unwrap());

        // One flipped byte is a different build.
        let mut bytes = std::fs::read(&agy).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(&agy, bytes).unwrap();
        let changed = sha256_file(&agy).unwrap();
        let error = verify(&agy, &digest).unwrap_err().to_string();
        assert!(error.contains("is not a verified build"), "{error}");
        assert!(
            error.contains(&format!("(sha256 {})", &changed[..12])),
            "{error}"
        );
        assert!(error.contains(&format!("supported: {LABEL}")), "{error}");
        assert!(error.contains("rtr bypass agy work"), "{error}");
        assert!(error.contains("docs/usage.md#agy-profiles"), "{error}");

        // Digests supplied outside the spec (the fixture hook) also match.
        let builds = [VerifiedBuild {
            sha256: "0000000000000000000000000000000000000000000000000000000000000000",
            label: LABEL,
        }];
        verify_against(&tool_specs::AGY, &tool(&agy), "work", &builds, &[changed]).unwrap();
    }

    #[test]
    fn unreadable_executables_are_refused() {
        let temp = tempfile::tempdir().unwrap();
        let sealed = temp.path().join("sealed");
        executable(&sealed, "#!/bin/sh\n");
        let digest = sha256_file(&sealed).unwrap();
        set_mode(&sealed, 0o111);
        let error = verify(&sealed, &digest).unwrap_err().to_string();
        set_mode(&sealed, 0o755);
        assert!(error.contains("cannot be read"), "{error}");
        assert!(error.contains("rtr bypass agy work"), "{error}");
    }

    #[test]
    fn commands_that_do_not_resolve_to_an_executable_file_are_refused() {
        let temp = tempfile::tempdir().unwrap();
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
            let error = verify(&command, &"0".repeat(64)).unwrap_err().to_string();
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
        assert!(verify_against(&tool_specs::AGY, &empty_command, "work", &[], &[]).is_err());
    }

    #[test]
    fn env_selected_tools_are_never_resolved_or_hashed() {
        // A command that does not exist would be refused for AGY.
        let missing = Path::new("/nonexistent/rtr-test/codex");
        assert_eq!(
            verify_isolation_support(&tool_specs::CODEX, &tool(missing), "work").unwrap(),
            None
        );
        assert_eq!(
            verify_isolation_support(&tool_specs::CLAUDE, &tool(missing), "work").unwrap(),
            None
        );
    }
}
