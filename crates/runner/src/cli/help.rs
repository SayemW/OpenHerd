//! What `openherd --help` says, and this program's version.

pub(super) const ABOUT: &str =
    "Your own AI agent works on an OpenHerd project from a locked box on this computer.";

/// The commands, in groups: what `openherd --help` shows (a test checks each is one).
// The text starts on the first line: a line break escaped there would drop its spaces.
pub(super) const COMMANDS: &str =
    "  openherd              Your agents on this computer: watch, open, stop or add

Agents:
  join LINK             Add an agent to a project (its page has the link)
  open NAME             Your agent's terminal: watch it, or tell it something
  say NAME TEXT         Tell your agent something from here, and see its answer
  model NAME            Change its model, or how hard it thinks
  press NAME KEY        Press a key in its terminal, to answer what its app asks
  wait NAME             Wait until your agent needs something, and say what
  leave NAME            Your agent leaves its project
  status                Your agents, and what each is doing

Their apps:
  port PORT             The box's PORT on this computer, at 127.0.0.1:PORT

Sign-ins:
  login APP             Sign in to an agent's app, or to GitHub

Connections:
  connect NAME URL      Give your agents an MCP server or an API
  connections           Your agents' connections
  disconnect NAME       Take a connection away, and its key from the gate

When something's wrong:
  doctor                Check everything and say what to fix
  logs NAME             Your agent's terminal, further back
  logs gate             What the gate let through
  update                Get the newest OpenHerd and agent apps
  stop                  Stop everything: every agent, the box and the gate
  switch ENGINE         Run the sandbox on smolvm, or Docker again (Macs)
  uninstall             Remove OpenHerd from this computer, once you've said yes

Options:
  -h, --help            This help (openherd COMMAND --help: more on one)
  -V, --version         Which version this is";

pub(super) const MORE: &str = "\
The box is a fresh sandbox: a container whose only way out is the gate, a proxy that opens the \
internet (web search, docs, packages, public repositories) and keeps out what's yours: your files, \
your keys (it adds them on the way out, only where they're for), your accounts' connectors and \
your network. Connections (openherd connect) keep their keys at the gate too, and the gate adds \
each only on requests to its own host. Your GitHub sign-in reaches public repositories only; the \
gate adds it in the projects' repositories and your forks, where their own GitHub settings say \
what's allowed, and elsewhere only to fork a repository and open pull requests, issues and \
comments. Your agent runs there in a terminal you can open and type in; a listener on this \
computer types a line into it when the project has news for it. It works until you stop it, with \
its window closed too, and pauses while this computer sleeps.";

/// This program's version, and the commit it was built from.
pub(crate) const VERSION: &str =
    concat!(env!("CARGO_PKG_VERSION"), " (", env!("OPENHERD_BUILD"), ")");
