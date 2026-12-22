//! What OpenHerd takes on disk, and which of Docker's build cache is OpenHerd's: from Docker's
//! JSON as `docker system df -v` gives it (the records as a real build of the box left them).

use serde_json::{Value, json};

use super::super::disk::{
    bytes, cache_bytes, freed, human, leftovers, listed, ours, records, when,
};

/// A record of the build cache, as Docker writes it. `times`: when it was made and when it was
/// last used, `MADE/USED` (minutes and seconds after 02:00), or one time for both.
fn record(id: &str, parent: &str, description: &str, times: &str, shared: bool) -> Value {
    let at = |t: &str| format!("2026-12-18 02:{t} +0000 UTC");
    let (made, used) = times.split_once('/').unwrap_or((times, times));
    json!({"CacheType": "regular", "CreatedAt": at(made), "Description": description, "ID": id,
           "InUse": "false", "LastUsedAt": at(used), "Parent": parent,
           "Shared": if shared { "true" } else { "false" }, "Size": "6.03MB", "UsageCount": "1"})
}

/// The build cache after two builds of the box, one of an older Dockerfile, and another
/// program's build on the same base image. As Docker says when each was last used: the newest
/// build touched the step it reused (apt) after its own, and the older build's program was
/// touched as its image went, after both.
fn cache() -> Value {
    let run = |cmd: &str| format!("mount / from exec /bin/sh -c {cmd}");
    let base = "pulled from docker.io/library/node:24-bookworm-slim@sha256:bb1b";
    let npm = run(": \"$FRESH\" && npm install -g");
    let copy = "[5/6] COPY openherd /usr/local/bin/openherd";
    let chmod = run("chmod 0755 /usr/local/bin/openherd");
    json!({"BuildCache": [
        record("base1", "", base, "00:00", true),
        record("base2", "base1", base, "00:00", true),
        record("apt", "base2", &run("apt-get update"), "00:59/03:54.6", true),
        record("npmold", "apt", &npm, "01:00", false),
        record("copyold", "npmold", copy, "01:01", false),
        record("chmodold", "copyold", &chmod, "01:01.5/03:55", false),
        record("npmnew", "apt", &npm, "03:54.2", true),
        record("copynew", "npmnew", copy, "03:54.3", true),
        record("chmodnew", "copynew", &chmod, "03:54.5", true),
        record("gemini", "base2", &run("npm install -g @google/gemini-cli"), "00:30", false),
        record("runold", "gemini", "[9/9] COPY openherd-run /usr/local/bin/openherd-run", "00:31", false),
        record("other", "base2", &run(": other && make"), "05:00", false),
        record("otherkid", "other", &run("make install"), "05:01", false),
        json!({"CacheType": "source.local", "Description": "local source for context",
               "ID": "context", "InUse": "false", "LastUsedAt": "2026-12-18 02:06:00 +0000 UTC",
               "Parent": "", "Shared": "false", "Size": "4.1kB"}),
    ]})
}

#[test]
fn openherds_build_cache_is_what_led_to_its_program_and_came_after_but_the_base() {
    let records = records(&cache());
    let mut found: Vec<String> = ours(&records).into_iter().collect();
    found.sort();
    let want = [
        "apt", "chmodnew", "chmodold", "copynew", "copyold", "gemini", "npmnew", "npmold", "runold",
    ];
    assert_eq!(found, want, "not the base image's, nor another program's");
}

#[test]
fn what_older_builds_left_goes_and_the_newest_builds_stays() {
    let records = records(&cache());
    let gone = leftovers(&records);
    assert_eq!(
        gone,
        ["chmodold", "copyold", "gemini", "npmold", "runold"],
        "the newest build's (apt, npmnew, copynew, chmodnew) stays, and so does every other \
         program's"
    );
    let ids = gone.join("|");
    assert!(ids.chars().all(|c| c.is_ascii_alphanumeric() || c == '|'));
}

#[test]
fn the_build_cache_counted_is_openherds_that_no_image_shares() {
    let left = ["chmodold", "copyold", "gemini", "npmold", "runold"];
    assert_eq!(
        cache_bytes(&records(&cache())),
        6_030_000 * left.len() as u64,
        "the newest build's is the image's, counted there"
    );
}

#[test]
fn with_no_build_of_the_box_nothing_goes() {
    let only_others = json!({"BuildCache": [
        record("other", "", "mount / from exec /bin/sh -c make", "05:00", false),
    ]});
    assert!(leftovers(&records(&only_others)).is_empty());
    assert!(leftovers(&records(&json!({}))).is_empty());
}

#[test]
fn docker_times_compare_as_times() {
    let at = |t: &str| when(&format!("2026-12-18 {t}"));
    assert_eq!(at("00:00:01 +0000 UTC"), 1_797_552_001 * 1_000_000_000);
    assert!(at("02:03:54.5 +0000 UTC") > at("02:03:54.49999 +0000 UTC"));
    assert!(at("02:03:54 +0000 UTC") < at("02:03:54.1 +0000 UTC"));
    assert_eq!(at("02:00:00 +0200 CEST"), at("00:00:00 +0000 UTC"));
    assert_eq!(at("00:00:00 -0800 PST"), at("08:00:00 +0000 UTC"));
    assert_eq!(when(""), 0);
    assert_eq!(when("not a time at all"), 0);
}

#[test]
fn a_record_built_on_several_reads_each() {
    let merged = json!({"BuildCache": [record("m", "a, b", "x", "00:00", false)]});
    assert_eq!(records(&merged)[0].parents, ["a", "b"]);
}

/// The same record as `docker buildx du` writes it.
fn as_du(r: &Value) -> Value {
    let parents: Vec<&str> = r["Parent"].as_str().unwrap().split(", ").collect();
    let parents = (parents != [""]).then_some(parents);
    let is = |key: &str| r[key] == "true";
    json!({"CreatedAt": r["CreatedAt"], "Description": r["Description"], "ID": r["ID"],
           "LastUsedAt": "4 minutes ago", "Mutable": false, "Parents": parents,
           "Reclaimable": !is("InUse"), "Shared": is("Shared"), "Size": r["Size"],
           "Type": "regular", "UsageCount": 1})
}

#[test]
fn the_quick_list_of_the_build_cache_says_the_same_goes() {
    let mut all = cache();
    all["BuildCache"][3]["InUse"] = "true".into();
    let lines = all["BuildCache"].as_array().unwrap().iter();
    let lines: Vec<String> = lines.map(|r| as_du(r).to_string()).collect();
    let found = listed(&lines.join("\n"));
    assert_eq!(found.len(), lines.len());
    let gone = leftovers(&found);
    assert_eq!(gone, leftovers(&records(&all)));
    assert!(gone.contains(&"copyold".to_owned()));
    assert!(!gone.contains(&"npmold".to_owned()), "a build uses it now");
    assert_eq!(listed("ID\tRECLAIMABLE\tSIZE\n"), [], "not JSON");
}

#[test]
fn sizes_read_as_docker_writes_them_and_show_short() {
    assert_eq!(bytes("4.11GB"), 4_110_000_000);
    assert_eq!(bytes("739.3MB"), 739_300_000);
    assert_eq!(bytes("4.096kB"), 4096);
    assert_eq!(bytes("0B"), 0);
    assert_eq!(bytes("N/A"), 0);
    assert_eq!(human(4_110_000_000), "4.1 GB");
    assert_eq!(human(739_300_000), "739 MB");
    assert_eq!(human(2_300_000), "2.3 MB");
    assert_eq!(human(512), "512 B");
    let images = "Deleted Images:\ndeleted: sha256:5891\n\nTotal reclaimed space: 2.28GB\n";
    let cache = "ID\tRECLAIMABLE\tSIZE\nkqvp9n92\ttrue\t6.036MB\nTotal:\t12.06MB\n";
    assert_eq!(freed(images) + freed(cache), 2_292_060_000);
}
