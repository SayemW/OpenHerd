//! The gate as it starts: its folder, and its rules also where they're elsewhere.

use super::Names;
use crate::gate::net::Net;
use crate::gate::{GateArgs, setup, tls::Tls};

#[tokio::test]
async fn the_gate_sets_itself_up_in_its_folder_and_reads_its_rules_where_its_told() {
    let dir = std::env::temp_dir().join(format!("openherd-gate-setup-{}", uuid::Uuid::new_v4()));
    let roots = Tls::web_roots();
    let rules = dir.join("rules").join("policy.json");
    let mut args = GateArgs {
        listen: String::new(),
        dir: dir.clone(),
        secrets: dir.join("secrets"),
        policy: None,
        keep: false,
    };
    let ctx = setup(&args, &roots, Net::new(Box::new(Names::default()))).unwrap();
    assert!(dir.join("ca").join("gate-ca.pem").is_file() && dir.join("keys").is_dir());
    assert!(dir.join("log").join("requests.jsonl").is_file());
    assert!(ctx.ca.certified("example.com").is_ok());
    assert!(ctx.gate.policy.get().sites.is_empty());

    std::fs::create_dir_all(rules.parent().unwrap()).unwrap();
    std::fs::write(&rules, r#"{"sites": ["openherd.example"]}"#).unwrap();
    args.policy = Some(rules);
    let ctx = setup(&args, &roots, Net::new(Box::new(Names::default()))).unwrap();
    assert!(ctx.gate.policy.get().sites.contains("openherd.example"));
    let _ = std::fs::remove_dir_all(&dir);
}
