//! What's OpenHerd's in Docker: told by its exact name and something only OpenHerd sets.

use serde_json::json;

use super::{Docker, Shared, container, fake, image, label, named, openherds};
use crate::fail::said;
use crate::paths::with_home;
use crate::run::with_fake;
use crate::uninstall::Report;
use crate::uninstall::docker::remove;

/// Removes OpenHerd's things from a Docker, in a home of its own.
fn removed(docker: &Shared, force: bool) -> anyhow::Result<Report> {
    let mut report = Report::default();
    let done = with_home(|_| with_fake(fake(docker), || remove(force, &mut report)));
    docker.borrow().was_careful();
    done.map(|()| report)
}

#[test]
fn everything_of_openherds_goes_and_nothing_else() {
    let mut things = openherds();
    things.push(image("id-older", &[], &label()));
    let others = [
        container("web", "id-nginx", &["shop"], &["shop-data"]),
        container("openherd-wordmark-db", "id-postgres", &["bridge"], &[]),
        named("network", "shop", &json!({})),
        named("network", "openherd-net2", &json!({})),
        named("volume", "shop-data", &json!({})),
        named("volume", "openherd-home-backup", &json!({})),
        named("volume", "my-openherd-work", &json!(null)),
        image("id-nginx", &["nginx:latest"], &json!(null)),
        image("id-mine", &["openherd-agent:mine"], &json!({})),
    ];
    things.extend(others.clone());
    let docker = Docker::new(things);
    let report = removed(&docker, false).unwrap();
    assert_eq!(
        docker.borrow().has(),
        Docker::new(others.to_vec()).borrow().has()
    );
    assert!(report.stays.is_empty(), "{:?}", report.stays);
    assert_eq!(
        report.goes,
        [
            "the containers openherd-box and openherd-gate",
            "the networks openherd-net and openherd-out",
            "the volumes openherd-home and openherd-work: every agent's folder and \
             conversations, with any work that isn't pushed",
            "the image openherd-agent:latest",
            "1 older image of the box",
        ]
    );
}

#[test]
fn a_thing_with_openherds_exact_name_but_not_its_mark_stays_and_is_named() {
    let things = vec![
        container("openherd-box", "id-nginx", &[], &[]),
        named("network", "openherd-net", &json!({"openherd": "1"})),
        named("volume", "openherd-home", &json!(null)),
        image("id-other", &["openherd-agent:latest"], &json!({})),
    ];
    let docker = Docker::new(things);
    let before = docker.borrow().has();
    let report = removed(&docker, false).unwrap();
    assert_eq!(docker.borrow().has(), before);
    assert!(report.goes.is_empty());
    for named in [
        "the container openherd-box",
        "the network openherd-net",
        "the volume openherd-home",
        "the image openherd-agent:latest",
    ] {
        assert!(
            report.stays.iter().any(|s| s.starts_with(named)),
            "{named}: {:?}",
            report.stays
        );
    }
}

/// A box made before its networks and volumes had a label: its own containers show they're its.
#[test]
fn what_openherds_own_containers_use_is_openherds() {
    let mut things = openherds();
    for thing in &mut things {
        if ["network", "volume"].contains(&thing.kind) {
            thing.about = json!({"Labels": null});
        }
    }
    // Another network of the same name isn't the one the box is on.
    let mut twin = named("network", "openherd-net", &json!({}));
    twin.id = "id-twin".into();
    things.push(twin);
    let docker = Docker::new(things);
    let report = removed(&docker, false).unwrap();
    assert_eq!(docker.borrow().has(), ["network openherd-net"]);
    assert_eq!(report.stays.len(), 1, "{:?}", report.stays);
}

#[test]
fn what_another_container_uses_stays_and_is_named() {
    let mut things = openherds();
    things.push(container(
        "mine",
        "id-openherd-agent:latest",
        &["openherd-out"],
        &["openherd-work"],
    ));
    let docker = Docker::new(things);
    let report = removed(&docker, false).unwrap();
    assert_eq!(
        docker.borrow().has(),
        [
            "network openherd-out",
            "volume openherd-work",
            "image openherd-agent:latest",
            "container mine",
        ]
    );
    assert_eq!(
        report.stays,
        [
            "the network openherd-out, used by mine",
            "the volume openherd-work, used by mine",
            "the image openherd-agent:latest, used by mine",
        ]
    );
}

#[test]
fn a_sign_in_that_didnt_finish_goes_too() {
    let mut things = openherds();
    let image = "id-openherd-agent:latest";
    things.push(container("openherd-signin-47594", image, &["bridge"], &[]));
    things.push(container("openherd-signin-page", "id-nginx", &[], &[]));
    let docker = Docker::new(things);
    let report = removed(&docker, false).unwrap();
    assert_eq!(docker.borrow().has(), ["container openherd-signin-page"]);
    assert!(report.stays.is_empty(), "{:?}", report.stays);
    let told = "1 sign-in that didn't finish".to_string();
    assert!(report.goes.contains(&told), "{:?}", report.goes);
}

#[test]
fn a_network_stays_for_a_container_that_never_started() {
    let mut things = openherds();
    let mut mine = container("mine", "id-nginx", &[], &[]);
    // Docker gives its network no ID until it starts.
    mine.about["NetworkSettings"] = json!({"Networks": {"openherd-out": {"NetworkID": ""}}});
    things.push(mine);
    let docker = Docker::new(things);
    let report = removed(&docker, false).unwrap();
    assert_eq!(
        docker.borrow().has(),
        ["network openherd-out", "container mine"]
    );
    assert_eq!(report.stays, ["the network openherd-out, used by mine"]);
}

#[test]
fn an_image_made_from_openherds_keeps_its_own_name() {
    let things = vec![
        image("id-a", &["openherd-agent:latest", "mine:1"], &label()),
        image("id-b", &["mine:2"], &label()),
    ];
    let docker = Docker::new(things);
    let report = removed(&docker, false).unwrap();
    assert_eq!(docker.borrow().has(), ["image mine:1", "image mine:2"]);
    assert_eq!(report.goes, ["the image openherd-agent:latest"]);
    assert_eq!(report.stays.len(), 2);
}

#[test]
fn what_docker_wont_remove_stops_it_unless_its_forced() {
    let docker = Docker::new(openherds());
    docker.borrow_mut().stuck = vec!["openherd-work".into()];
    let e = said(&removed(&docker, false).unwrap_err());
    assert!(e.contains("the volume openherd-work: it won't"), "{e}");
    assert_eq!(docker.borrow().has(), ["volume openherd-work"]);
    // Again: the rest is gone already, and that's fine.
    let report = removed(&docker, true).unwrap();
    assert_eq!(report.stays, ["the volume openherd-work: it won't"]);
    docker.borrow_mut().stuck.clear();
    let report = removed(&docker, false).unwrap();
    assert!(report.stays.is_empty() && docker.borrow().has().is_empty());
    let report = removed(&docker, false).unwrap();
    assert!(report.goes.is_empty() && report.stays.is_empty());
}

#[test]
fn docker_that_doesnt_answer_stops_it_unless_its_forced() {
    let docker = Docker::new(openherds());
    docker.borrow_mut().down = true;
    assert!(removed(&docker, false).is_err());
    let report = removed(&docker, true).unwrap();
    assert!(report.goes.is_empty());
    assert!(report.stays[0].starts_with("in Docker, which didn't answer"));
    assert_eq!(docker.borrow().things.len(), openherds().len());
}
