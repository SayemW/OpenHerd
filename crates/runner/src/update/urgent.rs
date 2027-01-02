//! Urgent fixes, such as for a hole in the sandbox: they go by the hour where other updates go by
//! the day ([`pace`]).
//!
//! Each release says how many urgent fixes there were up to it, in a line of its `SHA256SUMS`
//! (`# urgent N`, which the installers and `sha256sum` pass over): the number in
//! `crates/runner/URGENT`, which the pull request with such a fix raises by one. An OpenHerd with a
//! lower number lacks one, also when other releases came out since. Sparkle, which updates most Mac
//! apps, marks critical updates the same way: each release names the last version that was one.

use super::newer::DAY;

/// Seconds between looks for something newer, and between the steps of an update with an urgent
/// fix.
pub(super) const HOUR: f64 = 60.0 * 60.0;
/// What the line with the number starts with.
const MARK: &str = "# urgent ";

/// How many urgent fixes this OpenHerd has.
pub(super) fn here() -> u32 {
    number(include_str!("../../URGENT"))
}

/// How many the newest OpenHerd has, by its release's `sums`. None for one without the line.
pub(super) fn newest(sums: &str) -> u32 {
    sums.lines()
        .find_map(|line| line.strip_prefix(MARK))
        .map_or(0, number)
}

/// The number `text` is, or 0.
fn number(text: &str) -> u32 {
    text.trim().parse().unwrap_or(0)
}

/// How long an update waits, in seconds: between two fetches, two builds and after a failure, and
/// for every agent to be idle before it goes in all the same.
pub(super) fn pace(urgent: bool) -> f64 {
    if urgent { HOUR } else { DAY }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_says_how_many_urgent_fixes_it_has() {
        let sums = "ab  openherd-x\ncd  openherd-y\n";
        assert_eq!(newest(sums), 0, "none");
        assert_eq!(newest(&format!("{sums}{MARK}3\n")), 3);
        assert_eq!(newest(&format!("{sums}{MARK}three\n")), 0);
        let file = include_str!("../../URGENT");
        assert_eq!(file.trim_end(), here().to_string(), "a number, no more");
    }

    #[test]
    fn the_release_writes_the_line_this_reads() {
        let release = include_str!("../../../../.github/workflows/runner-release.yml");
        assert!(release.contains(&format!(r#"echo "{MARK}$(cat crates/runner/URGENT)""#)));
    }
}
