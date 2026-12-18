//! Each agent's own user in the box. Agents share the box, so each runs as a user of its own: a
//! number from 2000 (kept in its record), with its own home (`HOMES/NAME`, where its CLI keeps its
//! settings and MCP servers) and its own folder (`WORK/NAME`, which holds its key's placeholder),
//! both readable by it alone. The CLIs, the gate's certificate and the box's settings in `/etc`
//! stay shared, and no agent can change them.
//!
//! The box can't change who owns a file (it has no such capability), so a container of its own
//! does that (`setup.sh`): it holds the box's two volumes and nothing else, and has no network.
//! It makes each new agent's home and folder, and moves each agent that ran as the user agents
//! shared before (`SHARED`) to its own: its folder, and the conversation Claude Code or Codex
//! resumes. A moved agent's key gets a new placeholder, so a copy of the old one, which every
//! agent could read, no longer works. The box, as root, then names each agent's user in
//! `/etc/passwd` (`openherd box users`), which a box built again has lost.

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::path::Path;

use crate::agents::{Meta, agents, left_meta, rotate_key, save_left, save_meta, try_meta};
use crate::fail::stop;
use crate::run::{BOX, HOMES, IMAGE, WORK, last_chars, sh};

use super::BOX_BIN;

/// The setup container's script.
const SETUP: &str = include_str!("setup.sh");
/// The volume that holds the home agents shared, and the volume that holds every agent's folder
/// and home, as the box mounts them.
pub(super) const VOLUMES: [(&str, &str); 2] =
    [("openherd-home", "/home/agent"), ("openherd-work", WORK)];

/// What the setup container said.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Said {
    /// Each agent set up, and its user.
    pub(super) uids: Vec<(String, u32)>,
    /// The agents moved from the user agents shared.
    pub(super) moved: Vec<String>,
    /// The agents no longer here whose folder's key was taken out.
    pub(super) cleaned: Vec<String>,
    /// What couldn't be set up.
    pub(super) problems: Vec<String>,
}

/// What the setup container's lines say.
pub(super) fn parse(out: &str) -> Said {
    let mut said = Said::default();
    for line in out.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["uid", name, uid] => {
                if let Ok(uid) = uid.parse() {
                    said.uids.push(((*name).to_string(), uid));
                }
            }
            ["moved", name] => said.moved.push((*name).to_string()),
            ["cleaned", name] => said.cleaned.push((*name).to_string()),
            ["problem", rest @ ..] => said.problems.push(rest.join(" ")),
            _ => {}
        }
    }
    said
}

/// How Docker runs the setup container, for the agents in `set` (with their CLIs) and the other
/// agents here (`keep`, whose folders it leaves as they are): as root, with only the capabilities
/// to change owners and modes and to read as the shared user, and no network.
pub(super) fn setup_command(set: &[(String, String)], keep: &[String]) -> Vec<String> {
    let mut args: Vec<String> = [
        "docker",
        "run",
        "--rm",
        "--network",
        "none",
        "--user",
        "0:0",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
    ]
    .map(String::from)
    .to_vec();
    for cap in ["CHOWN", "DAC_OVERRIDE", "FOWNER", "SETUID", "SETGID"] {
        args.extend(["--cap-add".into(), cap.into()]);
    }
    for (volume, at) in VOLUMES {
        args.extend(["-v".into(), format!("{volume}:{at}")]);
    }
    args.extend(["--entrypoint", "sh", IMAGE, "-c", SETUP, "sh"].map(String::from));
    args.extend(set.iter().map(|(name, cli)| format!("+{name}:{cli}")));
    args.extend(keep.iter().map(|name| format!("={name}")));
    args
}

/// Sets up the agents in `set` (see the module), leaving the folders of the others here as they
/// are, and keeps what it says in their records.
pub(super) fn set_up(set: &[Meta]) -> anyhow::Result<Said> {
    let pairs: Vec<(String, String)> = set
        .iter()
        .map(|m| (m.name.clone(), m.agent.clone()))
        .collect();
    let keep: Vec<String> = agents()
        .into_iter()
        .map(|m| m.name)
        .filter(|n| !set.iter().any(|m| &m.name == n))
        .collect();
    let args = setup_command(&pairs, &keep);
    let out = sh(&args.iter().map(String::as_str).collect::<Vec<_>>());
    if !out.ok() {
        return Err(stop!(
            "Couldn't give the agents their own users in the box: {}. Run `openherd update`, or \
             `openherd doctor` to see what's wrong.",
            last_chars(&out.stderr, 400)
        ));
    }
    let said = parse(&out.stdout);
    keep_in_records(&said);
    Ok(said)
}

/// Keeps each agent's user in its record, and gives each moved agent, and each agent no longer
/// here whose key left the box, a new placeholder for its key.
fn keep_in_records(said: &Said) {
    for (name, uid) in &said.uids {
        update(name, |meta| meta.uid = Some(*uid));
        if said.moved.contains(name) {
            update(name, |meta| {
                // A record from before the gate kept the key has it only in the folder.
                if meta.key.is_none() {
                    meta.key = Some(super::folder_token(meta)).filter(|t| !t.is_empty());
                }
                rotate_key(meta);
            });
        }
    }
    for name in &said.cleaned {
        update(name, |meta| {
            rotate_key(meta);
        });
    }
}

/// Changes the agent's record (or its record under left) with `change`, and saves it.
fn update(name: &str, change: impl FnOnce(&mut Meta)) {
    if let Some(mut meta) = try_meta(name) {
        change(&mut meta);
        let _ = save_meta(&meta);
    } else if let Some(mut meta) = left_meta(name) {
        change(&mut meta);
        let _ = save_left(&meta);
    }
}

/// Names each agent's user in the box (`openherd box users`, as root): which of them have their
/// home and folder ready.
pub(super) fn name_users(users: &[(String, u32)]) -> Vec<String> {
    if users.is_empty() {
        return Vec::new();
    }
    let mut args = vec![
        "docker".to_string(),
        "exec".into(),
        "-u".into(),
        "root".into(),
        BOX.into(),
        BOX_BIN.into(),
        "box".into(),
        "users".into(),
    ];
    args.extend(users.iter().map(|(name, uid)| format!("{name}={uid}")));
    let out = sh(&args.iter().map(String::as_str).collect::<Vec<_>>());
    out.stdout
        .lines()
        .filter_map(|l| l.strip_prefix("ready "))
        .map(str::to_string)
        .collect()
}

/// Makes sure the agent runs as its own user, with its home and folder ready: set up the first
/// time (or moved from the shared user), and named again in a box built since. Its user.
pub(super) fn ensure_user(meta: &Meta) -> anyhow::Result<u32> {
    let name = &meta.name;
    if let Some(uid) = crate::agents::uid_of(name)
        && name_users(&[(name.clone(), uid)]).contains(name)
    {
        return Ok(uid);
    }
    let said = set_up(std::slice::from_ref(meta))?;
    let uid = said
        .uids
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, uid)| *uid);
    let Some(uid) = uid else {
        return Err(stop!(
            "Couldn't give {name} its own user in the box ({}). Run `openherd doctor` to see \
             what's wrong.",
            said.problems.join("; ")
        ));
    };
    if !name_users(&[(name.clone(), uid)]).contains(name) {
        return Err(stop!(
            "{name}'s home or folder in the box isn't its own. Run `openherd doctor` to see \
             what's wrong."
        ));
    }
    Ok(uid)
}

/// Gives every agent here its own user, after the box starts: one setup for all of them, and
/// each named in the box.
pub(super) fn set_up_all() -> anyhow::Result<()> {
    let here = agents();
    let said = set_up(&here)?;
    name_users(&said.uids);
    Ok(())
}

/// Gives each of `names`, agents in no project (the attack tests run as them), its own user in
/// the box, with the sign-ins' placeholders in its home: each name, and its user.
pub(crate) fn test_users(names: &[String]) -> anyhow::Result<Vec<(String, u32)>> {
    let mut users = Vec::new();
    for name in names {
        if try_meta(name).is_some() || left_meta(name).is_some() {
            return Err(stop!(
                "{name} is one of your agents: give the tests' agents other names."
            ));
        }
        let meta = Meta {
            name: name.clone(),
            agent: "claude".into(),
            ..Meta::default()
        };
        let uid = ensure_user(&meta)?;
        super::up::put_sign_ins(name, uid)?;
        users.push((name.clone(), uid));
    }
    Ok(users)
}

/// `openherd box users`, as root in the box: each agent's user (`NAME=UID`) in `/etc/passwd` and
/// `/etc/group`, and which agents have their home and folder as their own (`ready NAME`).
pub(super) fn users(entries: &[String]) -> anyhow::Result<()> {
    let wanted: Vec<(String, u32)> = entries
        .iter()
        .filter_map(|e| {
            let (name, uid) = e.split_once('=')?;
            Some((name.to_string(), uid.parse().ok()?))
        })
        .filter(|(name, uid)| *uid >= 2000 && valid_name(name))
        .collect();
    add_users(Path::new("/etc/passwd"), Path::new("/etc/group"), &wanted)?;
    let mut out = std::io::stdout().lock();
    for (name, uid) in &wanted {
        let ready = [format!("{HOMES}/{name}"), format!("{WORK}/{name}")]
            .iter()
            .all(|p| owned_dir(Path::new(p), *uid));
        if ready {
            writeln!(out, "ready {name}")?;
        }
    }
    Ok(())
}

/// Whether `name` is an agent's name: letters, digits and hyphens, not starting with a hyphen.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `path` is a folder (not a link to one) that `uid` owns.
pub(super) fn owned_dir(path: &Path, uid: u32) -> bool {
    let Ok(found) = std::fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        found.is_dir() && found.uid() == uid
    }
    #[cfg(not(unix))]
    {
        let _ = (found, uid);
        false
    }
}

/// Adds each user in `users` that `passwd` lacks, to it and to `group`.
pub(super) fn add_users(
    passwd: &Path,
    group: &Path,
    users: &[(String, u32)],
) -> anyhow::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .append(true)
        .open(passwd)?;
    file.lock()?; // another agent may be starting
    let mut known = String::new();
    file.read_to_string(&mut known)?; // through the locked file: a lock may bar any other
    let groups = std::fs::read_to_string(group)?;
    let (more, more_groups) = new_lines(&known, &groups, users);
    file.write_all(more.as_bytes())?;
    std::fs::OpenOptions::new()
        .append(true)
        .open(group)?
        .write_all(more_groups.as_bytes())?;
    Ok(())
}

/// The lines `passwd` and `group` need for `users`: each user named as its agent, unless the box
/// has a user of that name already (then `agentUID`), with a group of its own, its own home, and
/// no password.
pub(super) fn new_lines(passwd: &str, group: &str, users: &[(String, u32)]) -> (String, String) {
    let field = |text: &str, at: usize, value: &str| {
        text.lines()
            .any(|l| l.split(':').nth(at).is_some_and(|f| f == value))
    };
    let (mut lines, mut group_lines) = (String::new(), String::new());
    for (name, uid) in users {
        let id = uid.to_string();
        if field(passwd, 2, &id) || lines.contains(&format!(":{id}:{id}:")) {
            continue;
        }
        let taken = field(passwd, 0, name) || field(group, 0, name);
        let user = if taken {
            format!("agent{uid}")
        } else {
            name.clone()
        };
        let _ = writeln!(
            lines,
            "{user}:*:{uid}:{uid}:OpenHerd agent {name}:{HOMES}/{name}:/bin/bash"
        );
        if !field(group, 2, &id) {
            let _ = writeln!(group_lines, "{user}:x:{uid}:");
        }
    }
    (lines, group_lines)
}
