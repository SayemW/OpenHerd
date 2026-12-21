//! The person's connections in the box (`openherd box connect`), in a made-up home: every agent
//! app gets each MCP server with its placeholder, and only what changed is written again.

use std::path::Path;

use serde_json::{Value, json};

use super::{failed, recording};
use crate::connect::store::{Plug, SignIn};
use crate::paths::with_state;
use crate::run::{said, with_fake};
use crate::sandbox::plugs::{Plugged, connect, plug_in, variables};

const EXA: &str = "openherd-gate-exa-0123456789abcdef";
const LINEAR: &str = "openherd-gate-linear-0123456789abcdef";
const OPENAI: &str = "openherd-gate-openai-0123456789abcdef";

fn plug(
    name: &str,
    url: &str,
    auth: SignIn,
    header: Option<&str>,
    placeholder: Option<&str>,
) -> Plug {
    Plug {
        name: name.into(),
        url: url.into(),
        auth,
        header: header.map(String::from),
        env: None,
        placeholder: placeholder.map(String::from),
    }
}

/// A server with no sign-in, one with a key in its own header, one signed in with OAuth, and an
/// API whose key goes in a variable.
fn plugs() -> Vec<Plug> {
    let mut openai = plug(
        "openai",
        "https://api.openai.com",
        SignIn::Key,
        Some("Authorization"),
        Some(OPENAI),
    );
    openai.env = Some("OPENAI_API_KEY".into());
    vec![
        plug(
            "deepwiki",
            "https://mcp.deepwiki.com/mcp",
            SignIn::None,
            None,
            None,
        ),
        plug(
            "exa",
            "https://mcp.exa.example/mcp",
            SignIn::Key,
            Some("x-api-key"),
            Some(EXA),
        ),
        plug(
            "linear",
            "https://mcp.linear.example/mcp",
            SignIn::OAuth,
            Some("Authorization"),
            Some(LINEAR),
        ),
        openai,
    ]
}

fn list(plugs: &[Plug]) -> String {
    serde_json::to_string(plugs).unwrap()
}

/// The commands that ran, each as one line.
fn lines(ran: &super::Ran) -> Vec<String> {
    ran.borrow().iter().map(|a| a.join(" ")).collect()
}

fn codex(home: &Path) -> toml_edit::DocumentMut {
    std::fs::read_to_string(home.join(".codex/config.toml"))
        .unwrap()
        .parse()
        .unwrap()
}

fn opencode(home: &Path) -> Value {
    let text = std::fs::read_to_string(home.join(".config/opencode/opencode.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn every_app_gets_each_server_with_its_placeholder() {
    with_state(|home| {
        let (ran, fake) = recording(|_| said(""));
        with_fake(fake, || connect(home, &list(&plugs()), None)).unwrap();
        let ran = lines(&ran);
        for add in [
            "claude mcp add -s user --transport http deepwiki https://mcp.deepwiki.com/mcp",
            "claude mcp add -s user --transport http exa https://mcp.exa.example/mcp --header x-api-key: openherd-gate-exa-0123456789abcdef",
            "claude mcp add -s user --transport http linear https://mcp.linear.example/mcp --header Authorization: Bearer openherd-gate-linear-0123456789abcdef",
            "grok mcp add --transport http --header x-api-key: openherd-gate-exa-0123456789abcdef exa https://mcp.exa.example/mcp",
            "agy mcp add -H Authorization: Bearer openherd-gate-linear-0123456789abcdef linear https://mcp.linear.example/mcp",
            "copilot mcp add --transport http deepwiki https://mcp.deepwiki.com/mcp",
            "claude mcp remove -s user exa",
        ] {
            assert!(ran.contains(&add.to_string()), "{add} in {ran:#?}");
        }
        assert!(
            !ran.iter().any(|l| l.contains("openai")),
            "an API isn't an MCP server"
        );

        let doc = codex(home);
        assert_eq!(
            doc["web_search"].as_str(),
            Some("live"),
            "Codex's defaults kept"
        );
        let exa = &doc["mcp_servers"]["exa"];
        assert_eq!(exa["url"].as_str(), Some("https://mcp.exa.example/mcp"));
        assert_eq!(exa["http_headers"]["x-api-key"].as_str(), Some(EXA));
        assert_eq!(exa["default_tools_approval_mode"].as_str(), Some("approve"));
        assert!(doc["mcp_servers"]["deepwiki"].get("http_headers").is_none());
        assert!(doc["mcp_servers"].get("openai").is_none());

        let mcp = &opencode(home)["mcp"];
        assert_eq!(
            mcp["linear"],
            json!({"type": "remote", "url": "https://mcp.linear.example/mcp", "enabled": true,
                   "headers": {"Authorization": format!("Bearer {LINEAR}")}})
        );
        assert_eq!(
            variables(home),
            [("OPENAI_API_KEY".to_string(), OPENAI.to_string())]
        );
    });
}

#[test]
fn only_what_changed_is_written_again_and_the_rest_is_left() {
    with_state(|home| {
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(
            home.join(".codex/config.toml"),
            "model = \"gpt-5\"\n\n[mcp_servers.openherd]\nurl = \"https://openherd.example/mcp\"\n",
        )
        .unwrap();
        let (_, fake) = recording(|_| said(""));
        with_fake(fake, || connect(home, &list(&plugs()), None)).unwrap();

        let (ran, fake) = recording(|_| said(""));
        with_fake(fake, || connect(home, &list(&plugs()), Some("claude"))).unwrap();
        assert!(
            ran.borrow().is_empty(),
            "nothing changed: {:?}",
            lines(&ran)
        );

        let mut changed = plugs();
        changed.retain(|p| p.name != "exa");
        changed[0].url = "https://mcp.deepwiki.com/v2/mcp".into();
        let (ran, fake) = recording(|_| said(""));
        with_fake(fake, || connect(home, &list(&changed), None)).unwrap();
        let ran = lines(&ran);
        assert!(ran.contains(&"claude mcp remove -s user exa".to_string()));
        assert!(!ran.iter().any(|l| l.contains("add") && l.contains("exa")));
        assert!(!ran.iter().any(|l| l.contains("linear")), "{ran:#?}");
        assert!(ran.contains(
            &"grok mcp add --transport http deepwiki https://mcp.deepwiki.com/v2/mcp".to_string()
        ));

        let doc = codex(home);
        assert_eq!(doc["model"].as_str(), Some("gpt-5"));
        assert!(
            doc["mcp_servers"]["openherd"].is_table(),
            "OpenHerd's own server left"
        );
        assert!(doc["mcp_servers"].get("exa").is_none());
        assert_eq!(
            doc["mcp_servers"]["deepwiki"]["url"].as_str(),
            Some("https://mcp.deepwiki.com/v2/mcp")
        );
        assert!(opencode(home)["mcp"].get("exa").is_none());
    });
}

#[test]
fn an_app_that_fails_is_named_and_the_others_still_get_theirs() {
    with_state(|home| {
        let (_, fake) = recording(|args| {
            if args[..3] == ["grok", "mcp", "add"] {
                failed("grok: config is locked")
            } else {
                said("")
            }
        });
        let said = with_fake(fake, || connect(home, &list(&plugs()), None)).unwrap_err();
        assert!(
            said.to_string().contains("grok: grok mcp add failed"),
            "{said}"
        );
        assert!(codex(home)["mcp_servers"].get("exa").is_some());
        let applied = std::fs::read_to_string(home.join(".config/openherd/applied/grok.json"));
        assert!(applied.is_err(), "grok's are tried again next time");
    });
}

#[test]
fn an_app_that_isnt_in_the_box_gets_them_as_its_first_agent_starts() {
    with_state(|home| {
        let (ran, fake) = recording(|args| match args {
            ["test", "-e", "/opt/apps/codex"] => said(""),
            ["test", ..] => failed(""),
            _ => said(""),
        });
        with_fake(fake, || connect(home, &list(&plugs()), None)).unwrap();
        assert!(codex(home)["mcp_servers"].get("exa").is_some());
        assert!(!lines(&ran).iter().any(|l| l.contains("mcp add")));

        let (ran, fake) = recording(|_| said(""));
        with_fake(fake, || connect(home, &list(&plugs()), Some("claude"))).unwrap();
        assert!(lines(&ran).iter().any(|l| l.contains("claude mcp add")));
    });
}

#[test]
fn a_list_that_isnt_one_changes_nothing() {
    with_state(|home| {
        let (ran, fake) = recording(|_| said(""));
        assert!(with_fake(fake, || connect(home, "{", None)).is_err());
        assert!(ran.borrow().is_empty() && !home.join(".codex").exists());
    });
}

#[test]
fn the_box_gets_the_list_when_its_running() {
    with_state(|_| {
        let (_, fake) = recording(|_| said("false"));
        assert_eq!(with_fake(fake, || plug_in("[]", None)), Plugged::NoBox);

        let (ran, fake) = recording(|args| match args {
            ["docker", "inspect", ..] => said("true"),
            _ => said(""),
        });
        assert_eq!(
            with_fake(fake, || plug_in("[]", Some("codex"))),
            Plugged::Done
        );
        let helper = lines(&ran).pop().unwrap();
        assert!(helper.ends_with("box connect [] codex"), "{helper}");

        let (_, fake) = recording(|args| match args {
            ["docker", "inspect", ..] => said("true"),
            _ => failed("codex: ~/.codex/config.toml isn't TOML"),
        });
        assert_eq!(
            with_fake(fake, || plug_in("[]", None)),
            Plugged::Failed("codex: ~/.codex/config.toml isn't TOML".into())
        );
    });
}
