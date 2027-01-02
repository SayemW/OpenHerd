//! Moving the agents' files, their home and their folders in it, between Docker's volumes and
//! smolvm's disk, with no agent running. What they come from is only read, and where they go, what
//! was there stays until every file has arrived: whatever fails, a whole copy is left.

use crate::agents::agents;
use crate::fail::{said, stop};
use crate::run::{BOX, HOME_VOLUME, IMAGE, WORK_VOLUME, last_chars, pipe, sh, sh_checked};
use crate::sandbox::{down, human, make_volumes, need_docker};
use crate::ui;

use super::machine::remove;
use super::switch::Engine;
use super::{as_if, boxes, room};

/// Writes the agents' files from their home, `$1`, to its output, and last how much that was.
const PACK: &str = include_str!("pack.sh");
/// Puts them in the place of what's there, once all of that has arrived.
const UNPACK: &str = include_str!("unpack.sh");
/// Takes them out of a copy of smolvm's disk, with no smolvm, and then packs them.
const RESCUE: &str = concat!(include_str!("rescue.sh"), include_str!("pack.sh"));
/// Writes the bytes in the agents' files.
const SIZE: &str =
    "find /home/agent -type f -printf '%s\\n' | awk '{s += $1} END {printf \"%.0f\", s}'";
/// The room that's left besides, in bytes: 1 GB.
const SPARE: u64 = 1024 * 1024 * 1024;

/// Stops unless the files, now on `from`, fit where they go: asked while the agents work on.
pub(super) fn fits(from: Engine) -> anyhow::Result<()> {
    if nothing_on(from) {
        return Ok(());
    }
    let (needs, there, place) = match from {
        Engine::Docker => {
            as_if(false, need_docker)?;
            // Another Docker than the agents' (a context's, say) would have none of it.
            for volume in [HOME_VOLUME, WORK_VOLUME] {
                sh_checked(&["docker", "volume", "inspect", "-f", "{{.Name}}", volume])?;
            }
            let size = in_docker(&["sh", "-c", SIZE], &[]);
            let size: Vec<&str> = size.iter().map(String::as_str).collect();
            let needs = sh_checked(&size)?.trim().parse::<u64>().ok();
            // The disk from before goes first.
            let needs = needs.map(|needs| needs.saturating_sub(boxes::goes()));
            (needs, None, "this Mac")
        }
        Engine::Smolvm => {
            make_volumes()?;
            (room::bytes(&boxes::disk()), docker_free(), "Docker")
        }
    };
    // Docker's disk, and smolvm's, are files that grow on this Mac's.
    let here = fs4::available_space(crate::paths::home()).ok();
    let free = here.into_iter().chain(there).min();
    let (Some(needs), Some(free)) = (needs, free) else {
        return Ok(()); // it can't be told: the move itself fails if they don't
    };
    if free < needs + SPARE {
        return Err(stop!(
            "Your agents' files take {}, and {place} has {} free. Make room for them and 1 GB \
             more, then run this again. Nothing has changed.",
            human(needs),
            human(free)
        ));
    }
    Ok(())
}

/// Moves them from `from` to the other.
pub(super) fn move_files(from: Engine) -> anyhow::Result<()> {
    match from {
        Engine::Docker => to_smolvm(),
        Engine::Smolvm => to_docker(),
    }
}

/// Whether there are none of the agents' files on `engine`.
fn nothing_on(engine: Engine) -> bool {
    match engine {
        Engine::Docker => agents().is_empty(), // Docker may not even be here
        Engine::Smolvm => !boxes::has_files(),
    }
}

/// From smolvm's disk to Docker's volumes: through smolvm, or without it if it doesn't start.
fn to_docker() -> anyhow::Result<()> {
    if nothing_on(Engine::Smolvm) {
        return Ok(());
    }
    make_volumes()?;
    let step = ui::step("Moving your agents' files to Docker");
    // A machine that just started has none of the agents' programs running.
    let pack = ["sh", "-c", PACK, "sh", "/home/agent"];
    let unpack = ["sh", "-c", UNPACK];
    let moved = boxes::start_still()
        .and_then(|()| send(&in_smolvm(&pack, "--stream"), &in_docker(&unpack, &[])));
    boxes::down();
    if moved.is_ok() {
        step.done_as("Your agents' files are in Docker");
        return Ok(());
    }
    let unread = rescue().map_err(|why| {
        stop!(
            "{}\nThey're kept, on the disk they were on. To go on in Docker without them, move it \
             away: {}",
            said(&why),
            boxes::disk().display()
        )
    })?;
    boxes::keep_disk()?;
    step.done_as(
        "Your agents' files are in Docker, taken off smolvm's disk without smolvm. OpenHerd keeps \
         that disk too",
    );
    if !unread.is_empty() {
        ui::say(&format!(
            "Some of them couldn't be read from it, or not to their end:\n{}",
            last_chars(&unread, 600)
        ));
    }
    Ok(())
}

/// Takes them off a copy of smolvm's disk, with no smolvm, and gives what it says of those it
/// couldn't read.
fn rescue() -> anyhow::Result<String> {
    let copy = boxes::copy_of_disk()?;
    let disk = format!("{}:/disk", copy.display());
    let rescued = send(
        &in_docker(&["bash", "-c", RESCUE, "bash", "/home/rescued"], &[&disk]),
        &in_docker(&["sh", "-c", UNPACK], &[]),
    );
    let unread = std::fs::read_to_string(copy.join("unread")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(copy);
    // The names in it are the agents' words: nothing in them may steer the person's terminal.
    rescued.map(|()| unread.replace(|c: char| c.is_control() && c != '\n', " "))
}

/// From Docker's volumes to smolvm's disk, which has none of them yet.
fn to_smolvm() -> anyhow::Result<()> {
    as_if(false, || down(true));
    if nothing_on(Engine::Docker) {
        return Ok(());
    }
    let step = ui::step("Moving your agents' files to smolvm");
    let pack = ["sh", "-c", PACK, "sh", "/home/agent"];
    let unpack = ["sh", "-c", UNPACK];
    let moved =
        boxes::start_still().and_then(|()| send(&in_docker(&pack, &[]), &in_smolvm(&unpack, "-i")));
    remove(BOX)?;
    moved?;
    step.done_as("Your agents' files are on smolvm's disk");
    Ok(())
}

/// What's free on Docker's disk, in bytes.
fn docker_free() -> Option<u64> {
    let df = in_docker(&["df", "-Pk", "/home/agent"], &[]);
    let df: Vec<&str> = df.iter().map(String::as_str).collect();
    let kib = sh(&df)
        .stdout
        .lines()
        .last()?
        .split_whitespace()
        .nth(3)?
        .parse::<u64>();
    Some(kib.ok()? * 1024)
}

/// The command that runs `args` as root in a container with the agents' home and folders, and
/// `mounts` besides, and no network.
fn in_docker(args: &[&str], mounts: &[&str]) -> Vec<String> {
    let home = format!("{HOME_VOLUME}:/home/agent");
    let work = format!("{WORK_VOLUME}:{}", crate::run::WORK);
    let mut all = vec![
        "docker",
        "run",
        "--rm",
        "-i",
        "--user",
        "root",
        "--network",
        "none",
        "--entrypoint",
        "env",
        "-v",
        &home,
        "-v",
        &work,
    ];
    for mount in mounts {
        all.extend(["-v", mount]);
    }
    all.push(IMAGE);
    all.extend(args);
    all.into_iter().map(String::from).collect()
}

/// The command that runs `args` as root in smolvm's box: `how` is its input's or its output's.
fn in_smolvm(args: &[&str], how: &str) -> Vec<String> {
    let mut all = vec!["smolvm", BOX, "exec", how, "-u", "root", "--"];
    all.extend(args);
    all.into_iter().map(String::from).collect()
}

/// Has `to` read what `from` writes. Both must end well.
fn send(from: &[String], to: &[String]) -> anyhow::Result<()> {
    let from: Vec<&str> = from.iter().map(String::as_str).collect();
    let to: Vec<&str> = to.iter().map(String::as_str).collect();
    let out = pipe(&from, &to);
    if out.ok() {
        return Ok(());
    }
    Err(stop!(
        "Your agents' files couldn't be moved: {}",
        last_chars(&out.stderr, 300)
    ))
}
