//! Install a script that other processes will `exec`, without the
//! "Text file busy (os error 26)" flake.
//!
//! Tests run on many threads in one process. A thread that spawns a child
//! forks the whole descriptor table, so a script another thread has just
//! written (and still has open for writing) can sit in a child's table until
//! that child execs. Executing the script in that window fails with ETXTBSY.
//! `install_executable` writes under a temporary name, syncs and closes it,
//! renames it into place, then probes it until `exec` succeeds, which only
//! happens once no forked child still holds a write descriptor. The writer's
//! own descriptor is already closed, so no later fork can inherit it.
#![allow(dead_code)]

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const PROBE_ARGUMENT: &str = "--etxtbsy-probe";

const ETXTBSY: i32 = 26;

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

const PROBE_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Own a probe process group until the leader has been reaped.
struct ProbeChild {
    child: Child,
    reaped: bool,
}

impl ProbeChild {
    fn signal_group(&self) -> io::Result<()> {
        let group = libc::pid_t::try_from(self.child.id()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "probe process group is out of range",
            )
        })?;
        // SAFETY: this child was spawned as the leader of this process group
        // and has not been reaped while this method is called.
        let result = unsafe { libc::killpg(group, libc::SIGKILL) };
        if result == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::ESRCH) => Ok(()),
            // macOS answers EPERM instead of success when every member has
            // already exited and awaits reaping. Elsewhere it means a survivor.
            #[cfg(target_os = "macos")]
            Some(libc::EPERM) => Ok(()),
            _ => Err(error),
        }
    }

    /// Observe exit without reaping the leader, then sweep and reap the group.
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let child_id = libc::id_t::try_from(self.child.id()).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "probe child id is out of range")
        })?;
        // SAFETY: `info` is an output buffer and zero is a valid initial value
        // for the platform's siginfo_t representation.
        let mut info = unsafe { std::mem::zeroed::<libc::siginfo_t>() };
        // SAFETY: `info` is writable and `child_id` names this live, owned child.
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                child_id,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: waitid initialized the siginfo_t output buffer.
        if unsafe { info.si_pid() } == 0 {
            return Ok(None);
        }

        self.sweep_and_wait().map(Some)
    }

    /// Kill any surviving group member before reaping the leader.
    fn sweep_and_wait(&mut self) -> io::Result<ExitStatus> {
        let sweep_result = self.signal_group();
        let wait_result = self.child.wait();
        if wait_result.is_ok() {
            self.reaped = true;
        }
        sweep_result?;
        wait_result
    }
}

impl Drop for ProbeChild {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        let _ = self.signal_group();
        if self.child.wait().is_ok() {
            self.reaped = true;
        }
    }
}

/// Write `script` (which must start with a `#!` line) as an executable at `path`.
/// The script answers `--etxtbsy-probe` with an immediate success, before any
/// of its own logic runs, so probing never touches the test's recorded state.
pub fn install_executable(path: &Path, script: &str) {
    let (shebang, rest) = script
        .split_once('\n')
        .expect("a script needs a shebang line");
    assert!(shebang.starts_with("#!"), "a script needs a shebang line");
    let script = format!("{shebang}\n[ \"${{1:-}}\" = {PROBE_ARGUMENT} ] && exit 0\n{rest}");

    let parent = path.parent().expect("script directory");
    let name = path.file_name().expect("script name").to_string_lossy();
    let temporary = parent.join(format!(".{name}.installing"));
    {
        let mut file = fs::File::create(&temporary).expect("create script");
        file.write_all(script.as_bytes()).expect("write script");
        file.set_permissions(fs::Permissions::from_mode(0o755))
            .expect("chmod script");
        file.sync_all().expect("sync script");
    }
    fs::rename(&temporary, path).expect("publish script");

    probe_executable(path, PROBE_TIMEOUT).expect("probe script");
}

/// Probe `path` with [`PROBE_ARGUMENT`] until it exits successfully.
///
/// The whole probe, including `ETXTBSY` spawn retries, is bounded by
/// `timeout`. Every spawned child leads its own process group. Its group is
/// swept before the child is reaped on normal exit, timeout, wait error or
/// unwind. An exit that is not successful is a probe failure, never a pass.
pub fn probe_executable(path: &Path, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        let spawn_result = {
            let mut command = Command::new(path);
            command
                .arg(PROBE_ARGUMENT)
                .current_dir("/")
                .env_clear()
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
        };
        let mut child = match spawn_result {
            Err(error) if error.raw_os_error() == Some(ETXTBSY) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(format!(
                        "probe of {} timed out after {timeout:?} waiting to spawn: {error}",
                        path.display()
                    ));
                }
                std::thread::sleep(remaining.min(PROBE_POLL_INTERVAL));
                continue;
            }
            Err(error) => {
                return Err(format!(
                    "probe of {} failed to spawn: {error}",
                    path.display()
                ));
            }
            Ok(child) => ProbeChild {
                child,
                reaped: false,
            },
        };

        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => {
                    return Err(format!("probe of {} failed with {status}", path.display()));
                }
                Ok(None) => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return Err(format!(
                            "probe of {} timed out after {timeout:?}",
                            path.display()
                        ));
                    }
                    std::thread::sleep(remaining.min(PROBE_POLL_INTERVAL));
                }
                Err(error) => {
                    return Err(format!(
                        "probe of {} failed while waiting: {error}",
                        path.display()
                    ));
                }
            }
        }
    }
}
