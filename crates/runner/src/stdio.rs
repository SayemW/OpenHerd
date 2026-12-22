//! Windows gives a program that's started every handle its starter has that may be handed on, and
//! `openherd`'s own input and output are such handles. What it leaves running (Docker in WSL, an
//! agent's listener, its own update) would then hold them open: whatever reads what `openherd`
//! writes would wait for its end for as long as that runs.

use std::io;
use std::os::windows::io::{AsRawHandle, IntoRawHandle};

use filedescriptor::{FileDescriptor, StdioDescriptor};

/// Keeps `openherd`'s input and output its own, before it starts anything: a program it starts
/// gets only what it's handed, as with Node (libuv's `uv_disable_stdio_inheritance`). Each is
/// replaced by a copy that isn't handed on, and the first one closed.
pub(crate) fn keep_own() -> Result<(), filedescriptor::Error> {
    let copies = [
        (FileDescriptor::dup(&io::stdin())?, StdioDescriptor::Stdin),
        (FileDescriptor::dup(&io::stdout())?, StdioDescriptor::Stdout),
        (FileDescriptor::dup(&io::stderr())?, StdioDescriptor::Stderr),
    ];
    let mut firsts: Vec<FileDescriptor> = Vec::new();
    for (copy, which) in &copies {
        let first = FileDescriptor::redirect_stdio(copy, *which)?;
        if firsts
            .iter()
            .any(|f| f.as_raw_handle() == first.as_raw_handle())
        {
            // Its output and errors are one handle: closed once.
            let _ = first.into_raw_handle();
        } else {
            firsts.push(first);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// How long the program left running runs.
    const RUNS: Duration = Duration::from_secs(40);

    /// Not a test: what the one below runs, a program that leaves another running, as `openherd`
    /// does Docker.
    #[test]
    #[ignore = "run by what_openherd_writes_ends_when_it_does"]
    fn leaves_a_program_running() {
        super::keep_own().unwrap();
        println!("it still writes");
        // A ping a second.
        let mut left = Command::new("ping");
        left.args(["-n", &RUNS.as_secs().to_string(), "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        crate::listen::on_its_own(&mut left);
        let mut left = left.spawn().unwrap();
        assert!(left.try_wait().unwrap().is_none(), "it runs on");
        // One it does hand its output to still writes there.
        let mut handed = Command::new("cmd");
        handed.args(["/c", "echo so does this"]);
        assert!(handed.status().unwrap().success());
    }

    #[test]
    fn what_openherd_writes_ends_when_it_does() {
        let began = Instant::now();
        let mut starter = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture"])
            .arg("stdio::tests::leaves_a_program_running")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut wrote = String::new();
        let mut out = starter.stdout.take().unwrap();
        out.read_to_string(&mut wrote).unwrap();
        let took = began.elapsed();
        assert!(starter.wait().unwrap().success(), "{wrote}");
        assert!(wrote.contains("it still writes"), "{wrote}");
        assert!(wrote.contains("so does this"), "{wrote}");
        assert!(took < RUNS / 2, "it waited for the other: {took:?}");
    }
}
