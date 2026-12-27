//! Starting and stopping one outside program.

use super::room::{self, PrivateFolder, Watched};
use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
use std::{
    env,
    ffi::OsString,
    fs, io,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, OnceLock},
    time::Duration,
};

/// Lower CPU priority than the radio and the server (0 normal, 19 lowest).
const NICENESS: &str = "10";
/// More than any decoder needs, so that a broken one can't take the server down with it.
/// Memory is in KiB, the size of a file in halves of one, and that comes first. Set before
/// the program begins, so that it never runs without them.
const LIMITS: &str = "ulimit -f \"$1\"; shift; ulimit -d 2097152; ulimit -n 256; ulimit -c 0; exec \"$@\"";
/// What a program may write into its folder. The most that any was seen to need is 3 MB:
/// jt9 with a recording of two minutes. Those that read a stream write nothing.
pub const ROOM: u64 = 64 << 20;

/// What programs may read and run. The station's own data is not among it.
const SYSTEM: [&str; 9] = ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/etc", "/opt", "/proc"];
const READ: &str = "read-file,read-dir,execute";
/// Nothing else in `/dev`: radios are there too. Standard input and output need no
/// rule, because `/dev/stdin` and `/dev/stdout` lead to pipes that are open already.
const DEVICES: [&str; 5] = ["/dev/null", "/dev/zero", "/dev/full", "/dev/random", "/dev/urandom"];
const DEVICE: &str = "read-file,write-file";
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
    /// One that has written more bytes than this into its folder is stopped.
    pub room: u64,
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
    watched: Arc<Watched>,
    stopped: bool,
}

impl Program {
    /// Start in `folder`, with nothing of the server's own environment but PATH. They
    /// read what strangers send by radio, so they get no more than they need.
    pub fn start(&self, folder: &Path, more: &[&str], stdin: Stdio) -> io::Result<Running> {
        // Each of these replaces itself with the next, so the process is the same.
        let child = limited(self.room)
            .args(["nice", "-n", NICENESS])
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
        let watched = Watched::new(folder, self.room, pid(&child));
        Ok(Running { child, watched, stopped: false })
    }
}

fn pid(child: &Child) -> Option<Pid> {
    i32::try_from(child.id()).ok().and_then(Pid::from_raw)
}

/// Runs what is given to it as arguments, with an end to its memory, its open files and
/// the bytes in each file it writes.
pub fn limited(largest_file: u64) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", LIMITS, "sh", &(largest_file / 512).to_string()]);
    command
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
    DEVICES.iter().for_each(|path| allow(DEVICE, Path::new(path)));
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
    /// Whether the program itself has ended. Helpers it started may still run.
    pub fn has_ended(&self) -> bool {
        // Looking without collecting the result keeps its number from being
        // given to another program, so `stop` can still reach the helpers.
        let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        self.stopped || pid(&self.child).is_none_or(|pid| !matches!(waitid(WaitId::Pid(pid), look), Ok(None)))
    }

    /// The same as [`Self::stop`] without waiting for the end. Dropping it still has to follow.
    pub fn kill(&self) {
        self.watched.stop();
    }

    /// End the program and every helper it left behind. Always go through this
    /// and never wait for `child` elsewhere.
    pub fn stop(&mut self) -> io::Result<ExitStatus> {
        self.stopped = true;
        self.watched.stop();
        self.child.wait()
    }

    /// What to say about its end: that it wrote too much, or else this.
    pub fn why(&self, otherwise: io::Error) -> io::Error {
        self.watched.verdict().unwrap_or(otherwise)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Give programs their folders inside this one instead of the system's own
/// place, and remove those left by a server that was killed: they hold recorded
/// sound. Call it once, before any decoder runs.
pub fn use_folder(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    fs::set_permissions(folder, PermissionsExt::from_mode(0o700))?;
    let folder = folder.canonicalize()?;
    if let Some(system) = open_to_programs(&folder) {
        tracing::warn!(
            "DECODER PROGRAMS CAN READ THIS STATION'S KEYS AND RECORDINGS: its data is inside {system}, which they \
             need. Move the data folder somewhere else, such as /var/lib/cqusdr"
        );
    }
    room::clear(&folder)?;
    let _ = FOLDER.set(folder);
    Ok(())
}

/// The part of the system this folder is in, if programs may read that. Both without links.
pub(super) fn open_to_programs(folder: &Path) -> Option<&'static str> {
    SYSTEM.into_iter().find(|path| Path::new(path).canonicalize().is_ok_and(|system| folder.starts_with(system)))
}

/// A new folder only we can read, removed when dropped.
pub fn private_folder() -> io::Result<PrivateFolder> {
    PrivateFolder::new(FOLDER.get().map(PathBuf::as_path))
}
