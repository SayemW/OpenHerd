//! Whether Docker, or the box on smolvm, has room for agents' work, and what the person hears.

use crate::sandbox::room::{
    FLOOR, GIB, Kind, Level, MIB, Room, WANTED, free, gb, kind, parse_df, parse_info,
};

fn room(cpus: u32, memory_gib: u64, free_gib: Option<u64>, kind: Kind) -> Room {
    Room {
        cpus,
        memory: memory_gib * GIB,
        free: free_gib.map(|g| g * GIB),
        all: false,
        kind,
    }
}

#[test]
fn a_virtual_disk_has_no_more_room_than_the_computer_its_on() {
    let (big, small) = (Some(950 * GIB), Some(12 * GIB));
    for vm in [Kind::Desktop, Kind::Colima, Kind::Wsl] {
        assert_eq!(free(vm, big, small), (small, true), "the computer's less");
        assert_eq!(free(vm, small, big), (small, false), "the disk's less");
        assert_eq!(free(vm, big, None), (big, false));
        assert_eq!(free(vm, None, small), (None, false), "no box runs to ask");
    }
    // Docker's data may be on another disk than the person's folder.
    assert_eq!(free(Kind::Linux, big, small), (big, false));
    let full = Room {
        all: true,
        ..room(8, 12, Some(12), Kind::Wsl)
    };
    assert_eq!(full.level(), Level::Low);
    let said = full.said();
    assert!(
        said.contains("12 GB of free disk (all this computer"),
        "{said}"
    );
}

#[test]
fn docker_says_its_cpus_memory_and_kind_and_df_its_free_disk() {
    assert_eq!(
        parse_info("10 12503138304 docker-desktop Docker Desktop\n"),
        Some((10, 12_503_138_304, "docker-desktop", "Docker Desktop"))
    );
    assert_eq!(
        parse_info("2 3039526912 colima Ubuntu 24.04.4 LTS"),
        Some((2, 3_039_526_912, "colima", "Ubuntu 24.04.4 LTS"))
    );
    assert_eq!(parse_info(""), None);
    let df = "Filesystem     1024-blocks     Used Available Capacity Mounted on\n\
              overlay          102626232 20263716  77103252      21% /\n";
    assert_eq!(parse_df(df), Some(77_103_252 * 1024));
    assert_eq!(parse_df("df: /: No such file"), None);
    assert_eq!(kind("Docker Desktop", "docker-desktop"), Kind::Desktop);
    assert_eq!(kind("Ubuntu 24.04.4 LTS", "colima"), Kind::Colima);
    assert_eq!(kind("Ubuntu 24.04.4 LTS", "colima-work"), Kind::Colima);
}

#[test]
fn under_the_floor_an_agent_cant_work_and_under_what_apps_want_it_works_short() {
    // Docker Desktop's 8 GB on a 16 GB Mac: it reports 7.75 GiB.
    let desktop = Room {
        memory: 8_319_438_848,
        ..room(8, 0, Some(60), Kind::Desktop)
    };
    assert_eq!(desktop.level(), Level::Enough, "{}", desktop.said());
    assert_eq!(room(4, 8, None, Kind::Linux).level(), Level::Enough);
    // Colima's 1 GB, which its Linux reports as 955 MiB: the least an agent works in.
    let one = Room {
        memory: 1_001_631_744,
        ..room(1, 0, Some(19), Kind::Colima)
    };
    for low in [
        room(2, 12, Some(60), Kind::Colima),
        room(8, 4, Some(60), Kind::Colima),
        room(8, 12, Some(10), Kind::Colima),
        Room {
            free: Some(20 * MIB),
            ..one.clone()
        },
        one,
    ] {
        assert_eq!(low.level(), Level::Low, "{}", low.said());
        assert!(low.said().contains("colima start"), "{}", low.said());
    }
    // Colima's 0.75 GB (704 MiB), where the agent's CLI was killed; and a full disk.
    let three_quarters = Room {
        memory: 737_914_880,
        ..room(1, 0, Some(19), Kind::Desktop)
    };
    for short in [
        three_quarters.clone(),
        Room {
            free: Some(2 * MIB),
            ..room(4, 8, None, Kind::Desktop)
        },
    ] {
        assert_eq!(short.level(), Level::Short, "{}", short.said());
        assert!(short.said().contains("Resources"), "{}", short.said());
    }
    let said = three_quarters.said();
    assert!(said.contains("0.7 GB of memory"), "{said}");
    assert!(said.contains("at least 1 GB of memory"), "{said}");
}

#[test]
fn it_says_what_docker_has_and_how_to_give_it_more() {
    let wsl = room(2, 4, Some(93), Kind::Wsl).said();
    assert!(wsl.contains(".wslconfig"), "{wsl}");
    assert!(wsl.contains("2 CPUs, 4 GB of memory and 93 GB"), "{wsl}");
    let one = room(1, 1, Some(84), Kind::Colima).said();
    assert!(one.starts_with("Docker has 1 CPU, 1.0 GB"), "{one}");
    assert_eq!(gb(1_001_631_744), "0.9 GB");
    assert_eq!(gb(3 * GIB / 2), "1.5 GB");
    assert_eq!(gb(8_319_438_848), "8 GB");
    assert_eq!(gb(2 * MIB), "2 MB");
    assert!(FLOOR.said.starts_with("1 GB of memory"), "{}", FLOOR.said);
    assert!(WANTED.said.starts_with("4 CPUs, 8 GB"), "{}", WANTED.said);
}

#[test]
fn on_smolvm_its_the_share_of_this_mac_that_the_box_has() {
    let said = room(10, 12, Some(200), Kind::Smolvm).said();
    assert!(said.starts_with("The box has 10 CPUs, 12 GB"), "{said}");
    let short = room(8, 4, Some(200), Kind::Smolvm).said();
    assert!(!short.contains("Docker"), "{short}");
}
