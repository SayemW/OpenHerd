//! Each agent's own user in the box: the setup container (how it runs, what it says), the names
//! in `/etc/passwd`, and what changes in the agents' records.

use super::{PLACEHOLDER, agent, recording};
use crate::agents::{left_meta, save_left, save_meta, try_meta};
use crate::paths::with_state;
use crate::run::{HOMES, IMAGE, WORK, said, with_fake};
use crate::sandbox::users::{Said, add_users, new_lines, parse, set_up, setup_command, test_users};

#[test]
fn the_setup_container_has_no_network_and_only_the_capabilities_it_needs() {
    let args = setup_command(
        &[("calm-kiwi-58".into(), "claude".into())],
        &["quick-otter-12".into()],
    );
    let text = args.join(" ");
    assert!(text.starts_with("docker run --rm --network none --user 0:0 --cap-drop ALL"));
    let caps: Vec<&String> = args
        .iter()
        .zip(args.iter().skip(1))
        .filter(|(flag, _)| *flag == "--cap-add")
        .map(|(_, cap)| cap)
        .collect();
    assert_eq!(
        caps,
        ["CHOWN", "DAC_OVERRIDE", "FOWNER", "SETUID", "SETGID"]
    );
    assert!(text.contains("-v openherd-home:/home/agent"));
    assert!(text.contains(&format!("-v openherd-work:{WORK}")));
    assert!(text.contains(&format!("--entrypoint sh {IMAGE} -c")));
    assert_eq!(
        args[args.len() - 3..],
        ["sh", "+calm-kiwi-58:claude", "=quick-otter-12"]
    );
}

#[cfg(unix)]
#[test]
fn the_setup_script_is_sound_sh() {
    let script = setup_command(&[], &[]);
    let at = script.iter().position(|a| a == "-c").unwrap();
    let out = std::process::Command::new("sh")
        .args(["-n", "-c", &script[at + 1]])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn what_the_setup_container_says_is_read() {
    let said = parse(
        "moved calm-kiwi-58\nuid calm-kiwi-58 2001\nuid quick-otter-12 2002\ncleaned \
         old-one\nproblem odd-one folder\nnoise\nuid bad x\n",
    );
    assert_eq!(
        said,
        Said {
            uids: vec![
                ("calm-kiwi-58".into(), 2001),
                ("quick-otter-12".into(), 2002)
            ],
            moved: vec!["calm-kiwi-58".into()],
            cleaned: vec!["old-one".into()],
            problems: vec!["odd-one folder".into()],
        }
    );
}

#[test]
fn each_user_is_named_as_its_agent_unless_the_box_has_that_name() {
    let passwd = "root:x:0:0:root:/root:/bin/bash\nagent:x:1000:1000::/home/agent:/bin/bash\n\
                  kept:*:2001:2001::/x:/bin/bash\n";
    let group = "root:x:0:\nagent:x:1000:\n";
    let users = [
        ("calm-kiwi-58".to_string(), 2002),
        ("agent".to_string(), 2003),
        ("kept".to_string(), 2001),
        ("calm-kiwi-58".to_string(), 2002),
    ];
    let (lines, groups) = new_lines(passwd, group, &users);
    assert_eq!(
        lines,
        format!(
            "calm-kiwi-58:*:2002:2002:OpenHerd agent calm-kiwi-58:{HOMES}/calm-kiwi-58:/bin/bash\n\
             agent2003:*:2003:2003:OpenHerd agent agent:{HOMES}/agent:/bin/bash\n"
        )
    );
    assert_eq!(groups, "calm-kiwi-58:x:2002:\nagent2003:x:2003:\n");
}

#[test]
fn users_are_added_once() {
    with_state(|dir| {
        let (passwd, group) = (dir.join("passwd"), dir.join("group"));
        std::fs::write(&passwd, "root:x:0:0::/root:/bin/sh\n").unwrap();
        std::fs::write(&group, "root:x:0:\n").unwrap();
        let users = [("calm-kiwi-58".to_string(), 2001)];
        add_users(&passwd, &group, &users).unwrap();
        add_users(&passwd, &group, &users).unwrap();
        let text = std::fs::read_to_string(&passwd).unwrap();
        assert_eq!(text.matches(":2001:2001:").count(), 1);
        let groups = std::fs::read_to_string(&group).unwrap();
        assert_eq!(groups, "root:x:0:\ncalm-kiwi-58:x:2001:\n");
    });
}

#[test]
fn records_keep_their_users_and_moved_or_cleaned_keys_get_new_placeholders() {
    with_state(|dir| {
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        let old = "herd_gate_cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd";
        for p in [PLACEHOLDER, old] {
            std::fs::write(dir.join("keys").join(p), "herd_real").unwrap();
        }
        let mut here = agent("calm-kiwi-58", "claude");
        here.key = Some(PLACEHOLDER.into());
        save_meta(&here).unwrap();
        let mut gone = agent("old-one", "codex");
        gone.key = Some(old.into());
        save_left(&gone).unwrap();
        let (ran, fake) = recording(|args| {
            if args.contains(&"run") {
                said("moved calm-kiwi-58\nuid calm-kiwi-58 2005\ncleaned old-one\n")
            } else {
                said("")
            }
        });
        with_fake(fake, || set_up(&[here])).unwrap();
        let here = try_meta("calm-kiwi-58").unwrap();
        assert_eq!(here.uid, Some(2005));
        assert_ne!(here.key.as_deref(), Some(PLACEHOLDER));
        let gone = left_meta("old-one").unwrap();
        assert_ne!(gone.key.as_deref(), Some(old));
        assert!(!dir.join("keys").join(PLACEHOLDER).exists());
        assert!(!dir.join("keys").join(old).exists());
        assert_eq!(ran.borrow().len(), 1, "one container for all");
    });
}

#[test]
fn the_others_here_are_kept_as_they_are() {
    with_state(|_| {
        save_meta(&agent("calm-kiwi-58", "claude")).unwrap();
        save_meta(&agent("quick-otter-12", "codex")).unwrap();
        let (ran, fake) = recording(|_| said("uid quick-otter-12 2001\n"));
        with_fake(fake, || set_up(&[agent("quick-otter-12", "codex")])).unwrap();
        let args = ran.borrow()[0].clone();
        assert_eq!(
            args[args.len() - 2..],
            ["+quick-otter-12:codex", "=calm-kiwi-58"]
        );
    });
}

#[test]
fn a_setup_that_fails_says_what_to_do() {
    with_state(|_| {
        let (_, fake) = recording(|_| super::failed("no such image"));
        let e = with_fake(fake, || set_up(&[agent("quick-otter-12", "codex")])).unwrap_err();
        assert!(crate::fail::said(&e).contains("openherd update"));
    });
}

#[test]
fn an_agent_that_leaves_takes_its_key_out_of_the_box_and_gets_a_new_placeholder() {
    with_state(|dir| {
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        std::fs::write(dir.join("keys").join(PLACEHOLDER), "herd_real").unwrap();
        let mut me = agent("calm-kiwi-58", "claude");
        me.key = Some(PLACEHOLDER.into());
        me.uid = Some(2001);
        save_meta(&me).unwrap();
        let (ran, fake) = recording(|_| said(""));
        with_fake(fake, || crate::leaving::forget(&me)).unwrap();
        let token = format!("{WORK}/calm-kiwi-58/.openherd/token");
        let rm = ran
            .borrow()
            .iter()
            .find(|a| a.contains(&"rm".to_string()))
            .cloned()
            .unwrap();
        assert_eq!(rm[rm.len() - 3..], ["rm".to_string(), "-f".into(), token]);
        assert!(rm.contains(&"2001:2001".to_string()), "as the agent");
        let left = left_meta("calm-kiwi-58").unwrap();
        assert_ne!(left.key.as_deref(), Some(PLACEHOLDER));
        assert!(!dir.join("keys").join(PLACEHOLDER).exists());
        assert_eq!(
            left.uid,
            Some(2001),
            "its user stays, for when it comes back"
        );
    });
}

#[cfg(unix)]
#[test]
fn a_home_is_ready_only_as_a_folder_its_agent_owns() {
    use std::os::unix::fs::MetadataExt;
    with_state(|dir| {
        let me = std::fs::metadata(dir).unwrap().uid();
        assert!(crate::sandbox::users::owned_dir(dir, me));
        assert!(!crate::sandbox::users::owned_dir(dir, me + 1));
        let link = dir.join("link");
        std::os::unix::fs::symlink(dir, &link).unwrap();
        assert!(!crate::sandbox::users::owned_dir(&link, me), "not a link");
    });
}

#[test]
fn the_attack_tests_agents_get_users_of_their_own_and_no_record() {
    with_state(|dir| {
        let (ran, fake) = recording(|args| {
            if args.contains(&"run") {
                said("uid attack-one 2007\n")
            } else if args.contains(&"users") {
                said("ready attack-one\n")
            } else {
                said("")
            }
        });
        let users = with_fake(fake, || test_users(&["attack-one".into()])).unwrap();
        assert_eq!(users, [("attack-one".to_string(), 2007)]);
        let home = format!("HOME={HOMES}/attack-one");
        let puts: Vec<Vec<String>> = ran
            .borrow()
            .iter()
            .filter(|a| a.contains(&"-i".to_string()))
            .cloned()
            .collect();
        assert!(puts.iter().any(|a| a.contains(&".codex/auth.json".into())));
        for put in &puts {
            assert!(put.contains(&"2007:2007".into()) && put.contains(&home));
        }
        assert!(try_meta("attack-one").is_none());
        assert!(!dir.join("agents").join("attack-one.json").exists());
    });
}

#[test]
fn an_agent_of_the_persons_isnt_taken_for_the_attack_tests() {
    with_state(|_| {
        save_meta(&agent("calm-kiwi-58", "claude")).unwrap();
        let (ran, fake) = recording(|_| said(""));
        let e = with_fake(fake, || test_users(&["calm-kiwi-58".into()])).unwrap_err();
        assert!(crate::fail::said(&e).contains("other names"));
        assert!(ran.borrow().is_empty());
    });
}
