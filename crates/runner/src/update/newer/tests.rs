//! What there is to tell of, and once.

use super::*;

/// Whether the box runs this very build, as on Linux: then the two are one file's copies.
fn shared() -> bool {
    let (mine, theirs) = assets().unwrap();
    mine == theirs
}

/// A folder like the installer's: this program and the box's, with these bytes.
fn installed(here: &[u8], boxed: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("openherd-newer-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(program_in(&dir), here).unwrap();
    put_there(&dir, 0.0);
    let boxed = if shared() { here } else { boxed };
    std::fs::write(dir.join("openherd-box"), boxed).unwrap();
    dir
}

/// Says that the OpenHerd in `dir` was put there `at`, in seconds since 1970.
fn put_there(dir: &Path, at: f64) {
    let program = File::options().write(true).open(program_in(dir)).unwrap();
    program
        .set_modified(UNIX_EPOCH + Duration::from_secs_f64(at))
        .unwrap();
}

/// A `SHA256SUMS` naming these bytes for this computer and the box.
fn sums_for(here: &[u8], boxed: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let (mine, theirs) = assets().unwrap();
    let hex = |b: &[u8]| super::super::hex(&Sha256::digest(b));
    if shared() {
        return format!("{}  {mine}\n", hex(here));
    }
    format!("{}  {mine}\n{}  {theirs}\n", hex(here), hex(boxed))
}

#[test]
fn a_newer_openherd_is_told_of_once() {
    let dir = installed(b"old", b"old box");
    let at = Some(dir.as_path());
    let mut seen = Seen::default();
    let same = Some(sums_for(b"old", b"old box"));
    assert_eq!(update_seen(&mut seen, 1.0, same, None, at), None);
    let newer = sums_for(b"new", b"old box");
    let told = update_seen(&mut seen, DAY, Some(newer.clone()), None, at);
    assert_eq!(told, Some(News::Newer));
    assert_eq!(
        news_in(&seen, at, 2.0),
        Some(News::Newer),
        "said after commands"
    );
    assert_eq!(
        update_seen(&mut seen, 3.0, Some(newer), None, at),
        None,
        "once"
    );
    assert_eq!(
        update_seen(&mut seen, 4.0, None, None, at),
        None,
        "a look that fetched nothing keeps what it knew, and tells nothing again"
    );
    assert_eq!(news_in(&seen, at, 4.0), Some(News::Newer));
    assert_eq!(
        news_in(&seen, None, 4.0),
        None,
        "not for a build of one's own"
    );
    if !shared() {
        let newest = Some(sums_for(b"old", b"new box"));
        let told = update_seen(&mut seen, 2.0 * DAY, newest, None, at);
        assert_eq!(told, Some(News::Newer), "a newer box is a newer OpenHerd");
        std::fs::write(dir.join("openherd-box"), b"new box").unwrap();
        assert_eq!(
            news_in(&seen, at, 5.0),
            None,
            "once updated, nothing to say"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_newer_openherd_is_told_of_once_a_day_and_one_with_an_urgent_fix_at_once() {
    let dir = installed(b"old", b"old box");
    let at = Some(dir.as_path());
    let mut seen = Seen::default();
    let here = urgent::here();
    // An hour later each time: a release with these bytes and this many urgent fixes.
    let mut hour = 24.0;
    let mut look = |seen: &mut Seen, bytes: &[u8], fixes: u32| {
        hour += 1.0;
        let sums = format!("{}# urgent {fixes}\n", sums_for(bytes, b"old box"));
        update_seen(seen, hour * HOUR, Some(sums), None, at)
    };
    assert_eq!(look(&mut seen, b"1", here), Some(News::Newer));
    assert_eq!(look(&mut seen, b"2", here), None, "the day's second");
    assert!(!seen.urgent);
    assert_eq!(look(&mut seen, b"3", here + 1), Some(News::Urgent));
    assert!(seen.urgent);
    look(&mut seen, b"4", here + 1);
    let news = |seen: &Seen| news_in(seen, at, 2.0 * DAY);
    assert_eq!(news(&seen), Some(News::Urgent), "a later one has it too");
    // OpenHerd's own update puts that one in place, and the listener that looks runs on.
    seen.in_place();
    look(&mut seen, b"5", here + 1);
    assert_eq!(news(&seen), Some(News::Newer), "the next has no other fix");
    assert!(seen.urgent, "the box lacks it still");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_look_from_before_the_installer_ran_tells_of_nothing_newer() {
    let dir = installed(b"old", b"old box");
    let at = Some(dir.as_path());
    let mut seen = Seen::default();
    let then = Some(sums_for(b"newer", b"newer box"));
    assert_eq!(
        update_seen(&mut seen, DAY, then, None, at),
        Some(News::Newer)
    );
    // The installer puts one there that came out since that look.
    std::fs::write(program_in(&dir), b"newest").unwrap();
    std::fs::write(dir.join("openherd-box"), b"newest box").unwrap();
    put_there(&dir, DAY + 1.0);
    assert_eq!(news_in(&seen, at, DAY + 2.0), None, "it's the newest");
    let next = Some(sums_for(b"next", b"next box"));
    assert_eq!(
        update_seen(&mut seen, 2.0 * DAY, next, None, at),
        Some(News::Newer),
        "until a look finds another"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn apps_a_week_old_are_told_of_once_a_box() {
    let mut seen = Seen::default();
    let image = || Some("sha256:a".to_string());
    assert_eq!(update_seen(&mut seen, 0.0, None, image(), None), None);
    assert_eq!(update_seen(&mut seen, DAY, None, image(), None), None);
    let told = update_seen(&mut seen, WEEK, None, image(), None);
    assert_eq!(
        told,
        Some(News::OldApps),
        "a week after the box was first seen"
    );
    assert_eq!(news_in(&seen, None, WEEK + DAY), Some(News::OldApps));
    assert_eq!(update_seen(&mut seen, WEEK + DAY, None, None, None), None);
    let rebuilt = Some("sha256:b".to_string());
    see_image(&mut seen, rebuilt.clone(), WEEK + DAY);
    assert_eq!(news_in(&seen, None, WEEK + 2.0 * DAY), None, "a new box");
    let told = update_seen(&mut seen, 2.0 * WEEK + DAY, None, rebuilt, None);
    assert_eq!(told, Some(News::OldApps), "and a week later, again");
}

#[test]
fn what_a_look_found_is_kept_whole() {
    let dir = installed(b"", b"");
    let file = dir.join("update.json");
    assert_eq!(read(&file), Seen::default(), "no look yet");
    let seen = Seen {
        checked: 7.0,
        sums: "ab  openherd-x\n".into(),
        sums_at: 7.0,
        told: "ab cd".into(),
        told_at: 7.0,
        image: "sha256:a".into(),
        image_since: 3.0,
        told_image: String::new(),
        fetched: 0.0,
        tried: 0.0,
        failed: 0.0,
        ready: 0.0,
        urgent: true,
        fixes: 2,
    };
    write(&file, &seen);
    assert_eq!(read(&file), seen);
    std::fs::remove_dir_all(&dir).unwrap();
}
