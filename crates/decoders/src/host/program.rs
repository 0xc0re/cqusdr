//! Starting and stopping one outside program.

use rustix::process::{Pid, Resource, Rlimit, Signal, WaitId, WaitIdOptions, kill_process_group, prlimit, waitid};
use std::{
    env,
    ffi::OsString,
    fs, io,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::OnceLock,
    time::Duration,
};

/// Lower CPU priority than the radio and the server (0 normal, 19 lowest).
const NICENESS: &str = "10";
/// More than any decoder needs, so that a broken one can't take the server down with it.
const MOST_MEMORY: u64 = 2 << 30;
const MOST_FILES: u64 = 256;

/// What programs may read and run. The station's own data is not among it.
const SYSTEM: [&str; 9] = ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/etc", "/opt", "/proc"];
const READ: &str = "read-file,read-dir,execute";
const DEVICES: &str = "read-file,read-dir,write-file";
const OWN: &str = "read-file,read-dir,execute,write-file,truncate,remove-file,remove-dir,make-reg,make-dir,make-sock,\
                   make-fifo,make-sym,refer";

#[derive(Debug, Clone)]
pub struct Program {
    pub path: PathBuf,
    pub args: Vec<String>,
    /// Settings it reads from the folder it starts in: name and content.
    pub files: &'static [(&'static str, &'static str)],
    /// A run that takes longer is stopped. For a streaming program, None lets it
    /// run for good.
    pub time_limit: Option<Duration>,
}

/// Look a program up, by name in the usual folders or by path.
pub fn find_program(name: &Path) -> Result<PathBuf, String> {
    let usable = |p: &Path| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    if name.components().count() > 1 {
        let found = std::path::absolute(name).ok().filter(|p| usable(p));
        return found.ok_or_else(|| format!("{} is missing or cannot be run", name.display()));
    }
    let folders = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&folders)
        .map(|folder| folder.join(name))
        .find(|p| usable(p))
        .ok_or_else(|| format!("the program {} is not installed", name.display()))
}

/// A running program. Dropping it stops it, along with any helpers it started.
pub struct Running {
    pub child: Child,
    stopped: bool,
}

impl Program {
    /// Start in `folder`, with nothing of the server's own environment but PATH. They
    /// read what strangers send by radio, so they get no more than they need.
    pub fn start(&self, folder: &Path, more: &[&str], stdin: Stdio) -> io::Result<Running> {
        // Each of these replaces itself with the next, so the process is the same.
        let child = Command::new("nice")
            .args(["-n", NICENESS])
            .args(fence(&self.path, folder))
            .arg(&self.path)
            .args(&self.args)
            .args(more)
            .current_dir(folder)
            .env_clear()
            .env("PATH", env::var_os("PATH").unwrap_or_default())
            .env("HOME", folder)
            .env("TMPDIR", folder)
            .env("OMP_NUM_THREADS", "1")
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        let running = Running { child, stopped: false };
        if let Some(pid) = running.pid() {
            for (what, most) in [(Resource::Data, MOST_MEMORY), (Resource::Nofile, MOST_FILES), (Resource::Core, 0)] {
                let limit = Rlimit { current: Some(most), maximum: Some(most) };
                if let Err(e) = prlimit(Some(pid), what, limit) {
                    tracing::debug!("no limit for {}: {e}", self.path.display());
                }
            }
        }
        Ok(running)
    }
}

/// What to put before a program so that it finds only the system, itself and `folder`.
/// Empty where this computer can't do that, which is said once.
fn fence(program: &Path, folder: &Path) -> Vec<OsString> {
    static WORKS: OnceLock<bool> = OnceLock::new();
    let works = WORKS.get_or_init(|| {
        let mut test = fence_with(Path::new("/usr/bin/true"), Path::new("/usr")).into_iter();
        let mut command = Command::new(test.next().unwrap_or_default());
        command.args(test).arg("true").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let works = command.status().is_ok_and(|s| s.success());
        if !works {
            tracing::warn!(
                "decoder programs can read whatever the server can: this needs Linux with Landlock and setpriv 2.41"
            );
        }
        works
    });
    if *works { fence_with(program, folder) } else { Vec::new() }
}

fn fence_with(program: &Path, folder: &Path) -> Vec<OsString> {
    let mut all: Vec<OsString> = ["setpriv", "--no-new-privs", "--landlock-access", "fs"].map(OsString::from).into();
    let mut allow = |rights: &str, path: &Path| {
        // One that doesn't exist would be a mistake.
        if path.exists() {
            let mut rule = OsString::from(format!("path-beneath:{rights}:"));
            rule.push(path);
            all.extend(["--landlock-rule".into(), rule]);
        }
    };
    SYSTEM.iter().for_each(|path| allow(READ, Path::new(path)));
    allow(DEVICES, Path::new("/dev"));
    // Where it is, also when that is behind a link, with what lies beside it. That must
    // not be the station's own data.
    let real = program.canonicalize().unwrap_or_else(|_| program.into());
    for path in [program, &real] {
        match path.parent() {
            Some(beside) if !folder.starts_with(beside) => allow(READ, beside),
            _ => allow("read-file,execute", path),
        }
    }
    allow(OWN, folder);
    all.push("--".into());
    all
}

impl Running {
    fn pid(&self) -> Option<Pid> {
        i32::try_from(self.child.id()).ok().and_then(Pid::from_raw)
    }

    /// Whether the program itself has ended. Helpers it started may still run.
    pub fn has_ended(&self) -> bool {
        // Looking without collecting the result keeps its number from being
        // given to another program, so `stop` can still reach the helpers.
        let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        self.stopped || self.pid().is_none_or(|pid| !matches!(waitid(WaitId::Pid(pid), look), Ok(None)))
    }

    /// End the program and every helper it left behind. Always go through this
    /// and never wait for `child` elsewhere.
    pub fn stop(&mut self) -> io::Result<ExitStatus> {
        if !std::mem::replace(&mut self.stopped, true)
            && let Some(group) = self.pid()
        {
            // Fails only when all of it has ended already.
            let _ = kill_process_group(group, Signal::KILL);
        }
        self.child.wait()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

const PREFIX: &str = "cqusdr-";
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Give programs their folders inside this one instead of the system's own
/// place, and remove those left by a server that was killed: they hold recorded
/// sound. Call it once, before any decoder runs.
pub fn use_folder(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    fs::set_permissions(folder, PermissionsExt::from_mode(0o700))?;
    let folder = folder.canonicalize()?;
    clear(&folder)?;
    let _ = FOLDER.set(folder);
    Ok(())
}

pub fn clear(folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(PREFIX) && entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

/// A new folder only we can read, removed when dropped.
pub fn private_folder() -> io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(PREFIX).permissions(PermissionsExt::from_mode(0o700));
    FOLDER.get().map_or_else(|| builder.tempdir(), |folder| builder.tempdir_in(folder))
}
