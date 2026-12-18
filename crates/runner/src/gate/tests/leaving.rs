//! An agent that left its project: the gate refuses its placeholder from then on, so no agent
//! left in the box can act as it; and takes it again once it's back in its project.

use super::{Fixture, SITE, call};
use crate::agents::{Meta, left_meta, save_meta};
use crate::paths::with_state;
use crate::run::{Out, with_fake};

/// An agent in the project on `SITE`, with `key` as its placeholder.
fn agent(name: &str, key: &str) -> Meta {
    Meta {
        name: name.into(),
        agent: "claude".into(),
        project: "p".into(),
        site: format!("https://{SITE}"),
        key: Some(key.into()),
        ..Meta::default()
    }
}

#[test]
fn a_departed_agents_placeholder_is_refused() {
    with_state(|state| {
        // The gate's folder is the runner's state: `keys/` is the same folder to both.
        let fx = Fixture::at(state.to_path_buf());
        let real = format!("herd_{}left{}", "0".repeat(8), "3".repeat(28));
        let placeholder = fx.gate.keep_herd_key(&real).unwrap();
        let other = fx.gate.keep_herd_key("herd_otherotherotherother").unwrap();
        let gone = agent("gone-agent-9", &placeholder);
        save_meta(&gone).unwrap();
        save_meta(&agent("stays-here-10", &other)).unwrap();
        let wait = format!("https://{SITE}/v1/wait");
        let as_gone = call("GET", &wait).auth(&format!("Bearer {placeholder}"));
        let as_other = call("GET", &wait).auth(&format!("Bearer {other}"));
        let as_real = format!("Bearer {real}");
        fx.keyed("in its project", &as_gone, Some(&as_real));
        with_fake(Box::new(|_, _| Out::default()), || {
            crate::leaving::forget(&gone)
        })
        .unwrap();
        fx.refuses("once it left", &as_gone, Some("unknown to the gate"));
        fx.keyed(
            "another agent, still in the project",
            &as_other,
            Some("Bearer herd_otherotherotherother"),
        );
        crate::leaving::restore_key(&left_meta("gone-agent-9").unwrap()).unwrap();
        fx.keyed("back in its project", &as_gone, Some(&as_real));
    });
}
