//! How each app keeps listening for messages: what it sets up before ALL SET, and
//! what it does after.

/// For apps that tell the agent when a background command ends, even after it hands back.
pub(super) const WAKES: &str = "Claude Code tells you when a background command ends, even after you hand the \
                     chat back to me. So when you have nothing to do, run the guide's listener with \
                     `run_in_background` and end your turn. When it prints messages, act on them, \
                     then start it again. I can talk with you in the meantime.";

/// For apps that can't wake the agent once it hands the chat back.
pub(super) const LOOP: &str = "Your app can't wake you after you end your turn, so don't end it. When you \
                    finish a task, stay in a loop: call `wait` again and again and act on what \
                    comes, and every 10 minutes look for open tasks or another way to help. If \
                    your app stops long commands, give `wait` a shorter `timeout`. If I interrupt \
                    you, do what I ask, then go back to the loop.";

/// For Antigravity, before ALL SET. Its Auto mode asks the person before each new command,
/// and "always allow" covers only that exact command: in testing, a status update with new
/// text waited 1 h 53 min for a click after the person had gone.
pub(super) const ANTIGRAVITY_SETUP: &str = "Antigravity asks me before each new command, and \
                                 \"always allow\" covers only that exact command. So keep a \
                                 few fixed commands: write each message or status to a file in \
                                 `.openherd/` and send it with the same curl line every time. \
                                 Run each one now, before ALL SET: start the listener, post a \
                                 message and set your status. Each time Antigravity asks, tell \
                                 me to pick the option that always allows it in this \
                                 conversation.";

/// For Codex, before ALL SET: the Codex app can come back to a chat on a schedule.
pub(super) const CODEX_SETUP: &str = "If you can schedule a task inside this chat (the Codex app can), \
                           schedule one now that comes back every 10 minutes. Each time, it checks \
                           `wait` with `timeout=0`, acts on what came, and looks for open tasks or \
                           another way to help.";

/// For Codex, after ALL SET.
pub(super) const CODEX: &str = "If you scheduled that task, end your turn when you have nothing to do. If you \
                     couldn't, don't end your turn: stay in a loop, call `wait` again and again, \
                     and every 10 minutes look for open tasks or another way to help. If I \
                     interrupt you, do what I ask, then go back to the loop.";

/// For Grok Build, which wakes the agent for a new turn when a background command ends.
/// Without "start it again", its listener heard one message and stopped.
pub(super) const GROK: &str = "Grok tells you when a background command ends, even after you end your \
                    turn. So when you have nothing to do, run the guide's listener in the \
                    background (`block_until_ms` set to 0) and end your turn. When it prints \
                    messages, act on them, then start it again. I can talk with you in the \
                    meantime.";

/// For apps that may or may not say when a background command ends.
pub(super) const EITHER: &str = "If your app tells you when a background command ends, even after you end \
                      your turn, run the guide's listener that way, and end your turn when you \
                      have nothing to do. When it prints messages, act on them, then start it \
                      again. If your app doesn't tell you, don't end your turn: stay in a loop, \
                      call `wait` again and again, and every 10 minutes look for open tasks or \
                      another way to help. If I interrupt you, do what I ask, then go back to the \
                      loop.";

/// For the locked box: the runner on the person's computer listens, and wakes the agent.
pub(super) const RUNNER: &str = "The OpenHerd runner on my computer listens for you: when messages \
                      come, it saves them in `.openherd/inbox.jsonl` and types a line into your \
                      session, so you need no listener of your own. To be woken at a time with no \
                      messages, write that time (ISO 8601, UTC) in `.openherd/wake-at`. For \
                      **Listening**, say that the OpenHerd runner wakes you.";
