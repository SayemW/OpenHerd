//! A small virtual machine on this Mac: what it gets, as smolvm is told, and the lock macOS holds
//! it in. Both come from the one [`Machine`], so a machine is never given something its lock
//! doesn't allow, and its lock never allows what it wasn't given.
//!
//! Inside, agents are root of a Linux of their own, with a kernel of its own. The program that
//! runs the machine is this user's, so a hole in it would open all of this user's files: macOS's
//! own sandbox (Seatbelt, which Chrome and the agents' own apps use too) keeps it to the machine's
//! files. smolvm has no such lock on macOS yet.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::fail::stop;
use crate::run::{Out, last_chars, sh};

use super::program;

/// A folder of this Mac that a machine sees.
#[derive(Debug, Clone)]
pub(super) struct Folder {
    /// Where it is on this Mac.
    pub(super) here: PathBuf,
    /// Where the machine has it.
    pub(super) inside: &'static str,
    /// Whether the machine may write in it.
    pub(super) writes: bool,
}

/// A machine: everything it gets. What isn't here, it doesn't have.
#[derive(Debug, Clone, Default)]
pub(super) struct Machine {
    /// Its name, as a container's would be.
    pub(super) name: String,
    /// CPUs.
    pub(super) cpus: u32,
    /// Its memory at most, in MiB: this Mac gives it what it uses, and has the rest back.
    pub(super) memory_mib: u64,
    /// Its own disk at most, in GiB: a file that grows as it fills.
    pub(super) disk_gib: u32,
    /// What it's made from: a folder, an image's file here, or an image on the internet.
    pub(super) image: String,
    /// The folders of this Mac it sees.
    pub(super) folders: Vec<Folder>,
    /// A disk of its own besides, a file here.
    pub(super) disk: Option<PathBuf>,
    /// A socket of this Mac that it reaches, and where it has it.
    pub(super) reaches: Option<(PathBuf, &'static str)>,
    /// A socket in it that this Mac reaches, and where this Mac has it.
    pub(super) serves: Option<(&'static str, PathBuf)>,
    /// Whether it reaches the internet: never this Mac, nor the network it's in.
    pub(super) internet: bool,
    /// What its programs find in their environment.
    pub(super) env: Vec<(&'static str, String)>,
    /// What's noted on it, by name.
    pub(super) labels: Vec<(&'static str, String)>,
    /// The program it runs, which its image's own gives way to.
    pub(super) runs: Vec<String>,
}

impl Machine {
    /// What smolvm is told to make it.
    pub(super) fn args(&self) -> Vec<String> {
        let mut args: Vec<String> = vec![
            "--image".into(),
            self.image.clone(),
            "--cpus".into(),
            self.cpus.to_string(),
            "--mem".into(),
            self.memory_mib.to_string(),
            "--storage".into(),
            self.disk_gib.to_string(),
        ];
        if self.internet {
            args.extend(["--net".into(), "--block-private".into()]);
        }
        for folder in &self.folders {
            let only = if folder.writes { "" } else { ":ro" };
            let mount = format!("{}:{}{only}", folder.here.display(), folder.inside);
            args.extend(["-v".into(), mount]);
        }
        if let Some(disk) = &self.disk {
            args.extend(["--disk".into(), disk.display().to_string()]);
        }
        if let Some((here, inside)) = &self.reaches {
            args.extend([
                "--mount-socket".into(),
                format!("{}:{inside}", here.display()),
            ]);
        }
        if let Some((inside, here)) = &self.serves {
            args.extend([
                "--expose-socket".into(),
                format!("{inside}:{}", here.display()),
            ]);
        }
        for (k, v) in &self.env {
            args.extend(["-e".into(), format!("{k}={v}")]);
        }
        for (k, v) in &self.labels {
            args.extend(["--label".into(), format!("{k}={v}")]);
        }
        args.push("--".into());
        args.extend(self.runs.iter().cloned());
        args
    }

    /// The lock: what the program that runs the machine may do on this Mac. Everything else is
    /// refused: the person's files and keychain, other machines' files, starting programs, and
    /// (unless the machine reaches the internet) any network.
    pub(super) fn lock(&self) -> String {
        let program = program::folder();
        let own = program::data(&self.name);
        let local = Path::new(&self.image);
        let image = local.is_absolute().then(|| local.to_path_buf());
        let (mut reads, mut writes) = (vec![program.clone()], vec![own]);
        reads.extend(image);
        for folder in &self.folders {
            if folder.writes {
                writes.push(folder.here.clone());
            } else {
                reads.push(folder.here.clone());
            }
        }
        writes.extend(self.disk.clone());
        // A socket is made, and taken away, in the folder it's in.
        let served = self.serves.as_ref().and_then(|(_, here)| here.parent());
        writes.extend(served.map(Path::to_path_buf));

        let mut lock = runs_only(&program);
        // Where a machine that started says so.
        let _ = writeln!(
            lock,
            "(allow file-write* (regex #\"^{}/agent-rootfs/\\.smolvm-ready\\.\"))",
            escaped(&real(&program).to_string_lossy())
        );
        let all: Vec<&PathBuf> = reads.iter().chain(&writes).collect();
        allow(&mut lock, READ, &all);
        allow(&mut lock, WRITE, &writes.iter().collect::<Vec<_>>());
        if let Some((here, _)) = &self.reaches {
            allow(&mut lock, "network-outbound", &[here]);
        }
        if self.internet {
            lock.push_str(INTERNET);
        }
        lock
    }

    /// Makes it, with its lock: it doesn't run yet. None of its name may be there.
    pub(super) fn make(&self) -> anyhow::Result<()> {
        let lock = lock_file(&self.name);
        if let Some(dir) = lock.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::create_dir_all(program::data(&self.name).join("tmp"))?;
        std::fs::write(&lock, self.lock())?;
        let args = self.args();
        let mut all = vec!["smolvm", self.name.as_str(), "create"];
        all.extend(args.iter().map(String::as_str));
        went(&sh(&all), &format!("make {}", self.name))
    }

    /// Makes it and starts it.
    pub(super) fn start(&self) -> anyhow::Result<()> {
        self.make()?;
        start(&self.name)
    }

    /// Starts it as it was, with what's on its disk. One that still runs was cut off, by a window
    /// that closed, say: it stops first, since what it does now isn't known. One that isn't there,
    /// doesn't start, or was made another way is made anew.
    pub(super) fn start_again(&self) -> anyhow::Result<()> {
        let noted = lock_file(&self.name).with_extension("made");
        let made = self.args().join("\n");
        stop(&self.name);
        if std::fs::read_to_string(&noted).is_ok_and(|m| m == made) && start(&self.name).is_ok() {
            return Ok(());
        }
        remove(&self.name)?;
        self.start()?;
        Ok(std::fs::write(noted, made)?)
    }
}

/// What every machine's program needs of macOS: to run as it is, its libraries, and word of
/// changes in the folders it shows. A socket's path that's too long is reached through a folder of
/// links in /tmp: macOS looks at where a link leads, so those open nothing else.
const ALWAYS: &str = r#"(version 1)
(deny default)
(import "system.sb")
(allow process-fork)
(allow signal (target same-sandbox))
(allow process-info* (target same-sandbox))
(allow sysctl-read)
(allow file-read-metadata)
(allow file-read* file-write-data file-ioctl
    (literal "/dev/null") (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom"))
(allow file-read* file-write* (regex #"^/private/tmp/ks-[^/]+(/[^/]+)?$"))
(allow mach-lookup (global-name "com.apple.FSEvents"))
"#;

/// What a machine that reaches the internet needs besides: connections of this Mac's, and its
/// names. Which addresses it may reach, smolvm holds it to (`--block-private`).
const INTERNET: &str = r#"(allow system-socket)
(allow network-outbound (remote ip "*:*"))
(allow network-inbound (local ip "*:*"))
(allow network-bind (local ip "*:*"))
(allow file-read* (literal "/private/etc/resolv.conf") (literal "/private/var/run/resolv.conf")
    (literal "/private/etc/hosts"))
(allow mach-lookup (global-name "com.apple.dnssd.service"))
(allow network-outbound (literal "/private/var/run/mDNSResponder"))
"#;

/// What smolvm needs besides where it has a terminal (`exec -t`): which one isn't known here.
const TERMINAL: &str = r#"(allow file-read* file-write* file-ioctl
    (literal "/dev/tty") (regex #"^/dev/ttys[0-9]+$"))
"#;

/// What it needs besides to stop a machine: to end the program that runs it. macOS can't be told
/// which: smolvm goes by the process id and start time it noted in the machine's folder.
const ENDS: &str = "(allow signal)\n";

/// Reading, and writing, as a lock allows them.
const READ: &str = "file-read* file-map-executable";
const WRITE: &str = "file-write* network-bind network-inbound network-outbound";

/// The lock smolvm asks something of the machine `name` in, by `args`: to run a command in it, say,
/// or to stop. What smolvm knows of a machine is in the machine's own folder, where the program
/// that runs it writes: smolvm follows it only as far as this lets it. It opens that folder, and
/// nothing else of this Mac's files.
pub(super) fn asking(name: &str, args: &[&str]) -> String {
    let (program, data) = (program::folder(), program::data(name));
    let mut lock = runs_only(&program);
    allow(&mut lock, READ, &[&program, &data]);
    allow(&mut lock, WRITE, &[&data]);
    if matches!(args.first(), Some(&("stop" | "delete"))) {
        lock.push_str(ENDS);
    }
    if args.iter().take_while(|a| **a != "--").any(|a| *a == "-t") {
        lock.push_str(TERMINAL);
    }
    lock
}

/// A lock that lets smolvm itself run, from `folder`, and no other program.
fn runs_only(folder: &Path) -> String {
    let binary = quoted(&folder.join(program::BINARY));
    format!("{ALWAYS}(allow process-exec (literal {binary}))\n")
}

/// Adds to `lock` that `what` is allowed in each of `places` (a folder with all in it, or a file).
fn allow(lock: &mut String, what: &str, places: &[&PathBuf]) {
    let _ = write!(lock, "(allow {what}");
    for place in places {
        let _ = write!(lock, " (subpath {})", quoted(place));
    }
    lock.push_str(")\n");
}

/// `place` as macOS's sandbox sees it, with the links on the way to it followed, and never `place`
/// itself: a program that writes there can put a link in its place, which would open what that
/// leads to.
fn real(place: &Path) -> PathBuf {
    match (place.parent(), place.file_name()) {
        (Some(dir), Some(name)) => dir.canonicalize().unwrap_or_else(|_| real(dir)).join(name),
        _ => place.to_path_buf(),
    }
}

/// `place` as a lock names it.
fn quoted(place: &Path) -> String {
    let text = real(place).to_string_lossy().into_owned();
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `text` in a lock's pattern, where it stands for itself.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !c.is_alphanumeric() && !matches!(c, '/' | '_' | '-' | ' ') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The lock of the machine `name`: outside every folder a machine may write in.
pub(super) fn lock_file(name: &str) -> PathBuf {
    crate::paths::path(&["smolvm", "locks"]).join(format!("{name}.sb"))
}

/// Starts the machine `name`, in its lock.
pub(super) fn start(name: &str) -> anyhow::Result<()> {
    went(&sh(&["smolvm", name, "start"]), &format!("start {name}"))
}

/// Stops the machine `name`: what its programs wrote is on its disk then.
pub(super) fn stop(name: &str) {
    sh(&["smolvm", name, "stop"]);
}

/// Stops the machine `name`, if there's one, and takes it away with its own disk.
pub(crate) fn remove(name: &str) -> anyhow::Result<()> {
    stop(name);
    let gone = sh(&["smolvm", name, "delete", "-f"]);
    if running(name) {
        return went(&gone, &format!("stop {name}"))
            .and_then(|()| Err(stop!("smolvm couldn't stop {name}: it runs still.")));
    }
    Ok(())
}

/// Whether the machine `name` runs.
pub(crate) fn running(name: &str) -> bool {
    let out = sh(&["smolvm", name, "status"]);
    out.ok() && out.stdout.contains(": running")
}

/// What smolvm did, as it should have: else what it said, from its error on, if it names one. What
/// comes before are its notes, which it writes each time.
pub(super) fn went(out: &Out, what: &str) -> anyhow::Result<()> {
    if out.ok() {
        return Ok(());
    }
    let said = format!("{}\n{}", out.stdout, out.stderr);
    let why = said.rfind("\nError: ").map_or(&*said, |at| &said[at..]);
    Err(stop!("smolvm couldn't {what}: {}", last_chars(why, 600)))
}
