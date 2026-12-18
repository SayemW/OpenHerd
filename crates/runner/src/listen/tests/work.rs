//! An agent's background work, from the box's processes, as each app leaves them: what a restart
//! stops beyond the app and its helpers.

use super::super::work::{Procs, Restart};

/// The box with two agents, as `Procs::look` reads it. `quick-otter-12` runs Claude Code, with an
/// MCP server of its own and two background shells (one running `npm run dev`, one
/// `gh run watch`), and left `sleep 280` running in its folder with `&`. `codey` runs Codex, with
/// its code-mode host, an MCP server and a background terminal. `cop` runs Copilot, with a shell
/// that waits. A service runs elsewhere.
const BOX: &str = "quick-otter-12 100
codey 200
cop 400
<<ps>>
      1       0       1 /sbin/docker-init -- /usr/local/bin/entrypoint.sh sleep infinity
      7       1       1 sleep infinity
     50       1      50 tmux -u new-session -d -s quick-otter-12 -x 200 -y 50
    100      50     100 /usr/local/bin/openherd box session {\"agent\":\"claude\"}
    101     100     100 claude --dangerously-skip-permissions --resume s
    102     101     100 python3 /home/agent/mcp/server.py
    110     101     110 /bin/bash -c source /home/agent/.claude/shell-snapshots/x.sh && eval 'npm run dev'
    111     110     110 npm run dev
    112     111     110 sh -c vite
    113     112     110 node /home/agent/openherd/quick-otter-12/node_modules/.bin/vite
    120     101     120 /bin/bash -c -l source /home/agent/.claude/x.sh && eval 'gh run watch 123'
    121     120     120 gh run watch 123
    200      50     200 /usr/local/bin/openherd box session {\"agent\":\"codex\"}
    201     200     200 /usr/local/lib/codex --dangerously-bypass-approvals-and-sandbox --no-daemon
    202     201     200 /usr/local/lib/codex-code-mode-host --listen grpc+stdio://
    203     201     200 python3 /tmp/mcp.py
    210     201     210 sleep 300
    300       1     299 sleep 280
    301       1     301 postgres -D /var/lib/postgresql/16/main
    400      50     400 /usr/local/bin/openherd box session {\"agent\":\"copilot\"}
    401     400     400 node /usr/local/bin/copilot --allow-all --no-auto-update
    402     401     400 /usr/local/lib/copilot --allow-all --no-auto-update
    410     402     410 /bin/bash --norc --noprofile
<<cwd>>
7 /
50 /home/agent/openherd/quick-otter-12
300 /home/agent/openherd/quick-otter-12/app
301 /var/lib/postgresql
";

fn work(name: &str, what: Restart) -> Vec<String> {
    Procs::parse(BOX).work(name, &format!("/home/agent/openherd/{name}"), what)
}

#[test]
fn what_an_app_started_in_a_session_of_its_own_is_work_and_its_helpers_arent() {
    assert_eq!(
        work("quick-otter-12", Restart::Terminal),
        ["npm run dev", "gh run watch 123"],
        "each command named once, without the shell that runs it"
    );
    assert_eq!(work("codey", Restart::Terminal), ["sleep 300"]);
}

#[test]
fn a_shell_that_waits_for_a_command_isnt_work() {
    assert!(work("cop", Restart::Box).is_empty());
}

#[test]
fn what_runs_in_an_agents_folder_after_its_shell_ended_stops_with_the_box_only() {
    assert_eq!(
        work("quick-otter-12", Restart::Box),
        ["npm run dev", "gh run watch 123", "sleep 280"],
        "tmux, though it started there, is no one's; nor is a service elsewhere"
    );
    assert_eq!(work("codey", Restart::Box), ["sleep 300"]);
}

#[test]
fn a_script_is_work_and_a_long_command_is_cut() {
    let long = format!("node {}", "x".repeat(100));
    let text = format!(
        "a 10\n<<ps>>\n10 1 10 openherd box session\n11 10 10 claude\n12 11 12 bash build.sh\n\
         13 11 13 {long}\n<<cwd>>\n"
    );
    let named = Procs::parse(&text).work("a", "/home/agent/openherd/a", Restart::Terminal);
    assert_eq!(named[0], "bash build.sh");
    assert!(named[1].ends_with('…') && named[1].chars().count() == 60);
}

#[test]
fn a_box_that_doesnt_run_has_no_work() {
    assert!(Procs::parse("").work("a", "/x", Restart::Box).is_empty());
}
