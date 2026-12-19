//! The agent's terminal as `leave`, `say` and `status` quote it: lines its app wrapped to fit the
//! terminal read as one again, and the rest stay as they are.

use super::super::terminal::tail;

/// Codex's screen in the box's 200-column terminal, as it showed there: its answer, which it
/// wrapped to fit, and below it its input box and status bar.
fn codex_screen() -> String {
    let answer = [
        concat!(
            "• The quick brown fox jumps over the lazy dog while the agent writes a long status ",
            "update about the pull request it opened, the tests it ran, the versions of Python ",
            "and Node it used, and what it plans"
        ),
        concat!(
            "  to do next once the reviewers have had a look at the branch and left their ",
            "comments on the code, so that the line is well over two hundred columns wide and ",
            "wraps in the terminal. Then a second"
        ),
        "  paragraph: Done.",
    ];
    assert_eq!(
        answer.map(|l| l.chars().count()),
        [200, 194, 18],
        "as Codex wrapped it"
    );
    let rule = "─".repeat(200);
    let bar = format!(
        "  ← for agents · ? for shortcuts{}⚠ 2 warnings · f2 to view",
        " ".repeat(140)
    );
    format!(
        "{}\n\n  Worked for 3s • 00:41\n\n{rule}\n› Ask Codex to do anything\n{rule}\n  gpt · \
         /tmp/x\n{bar}\n",
        answer.join("\n")
    )
}

#[test]
fn lines_an_app_wrapped_read_as_one() {
    let lines = tail(Some(&codex_screen()), 7);
    let answer = lines.iter().find(|l| l.starts_with("• The quick")).unwrap();
    assert!(answer.ends_with(
        "what it plans to do next once the reviewers have had a look at the \
         branch and left their comments on the code, so that the line is well over two hundred \
         columns wide and wraps in the terminal. Then a second paragraph: Done."
    ));
    // Lines of their own stay so: the time it took, the rules, its input box, its status bar.
    assert_eq!(lines.len(), 7, "{lines:#?}");
    assert!(lines.contains(&"  Worked for 3s • 00:41".to_string()));
    assert!(lines.contains(&"› Ask Codex to do anything".to_string()));
    assert!(lines.last().unwrap().starts_with("  ← for agents"));
}

#[test]
fn a_wrapped_line_may_go_on_with_any_word() {
    let full = format!("{} with the token in", "a".repeat(180));
    for word in [".openherd/token:", "~/notes", "--force", "@wren", "(all"] {
        let screen = format!("{full}\n  {word} then more\n{}\n", "─".repeat(200));
        let joined = format!("{full} {word} then more");
        assert_eq!(tail(Some(&screen), 5)[0], joined);
    }
    for mark in ["-", "•", "›", "│", "⎿"] {
        let screen = format!("{full}\n{mark} a line of its own\n{}\n", "─".repeat(200));
        assert_eq!(tail(Some(&screen), 5)[0], full, "{mark}");
    }
}

#[test]
fn short_lines_stay_short() {
    let screen = "Done: 3 files changed.\nNext: the tests.\n";
    assert_eq!(
        tail(Some(screen), 5),
        ["Done: 3 files changed.", "Next: the tests."],
        "a screen this narrow wraps nothing"
    );
    let list = format!("{}\n- second item\n{}\n", "a".repeat(199), "─".repeat(200));
    assert_eq!(
        tail(Some(&list), 5).len(),
        3,
        "a new item isn't a wrapped line"
    );
}
