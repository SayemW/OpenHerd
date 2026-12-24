//! This computer's graphics cards, for the agents: the box gets them by itself, when there are
//! any. The Linux that Docker runs on says which, and each kind comes in its standard way:
//!
//! - In Windows' Linux (WSL), every maker's cards are one device, `/dev/dxg`, and Windows puts
//!   their drivers in `/usr/lib/wsl`. Both go in, as Microsoft shares them
//!   (<https://github.com/microsoft/wslg/blob/main/samples/container/Containers.md>), and
//!   `entrypoint.sh` tells programs where the drivers are. It needs nothing of NVIDIA's.
//! - On Linux, AMD's and Intel's are render nodes, `/dev/dri/renderD*`, with `/dev/kfd` for
//!   computing on AMD's, as AMD shares them
//!   (<https://rocm.docs.amd.com/projects/install-on-linux/en/latest/how-to/docker.html>). They
//!   compute and draw, and never reach the screen, which `/dev/dri/card*` would.
//! - On Linux, NVIDIA's come in by Docker's `--gpus`, which needs NVIDIA's Container Toolkit.
//!
//! Docker's Linux on a Mac has none.

use std::collections::BTreeSet;

use crate::run::{IMAGE, in_box, sh_input};

/// Where Windows puts its cards' drivers in its Linux.
const WSL_DRIVERS: &str = "/usr/lib/wsl";
/// NVIDIA, as its cards name their maker.
const NVIDIA: &str = "0x10de";
/// How to have Docker on Linux share NVIDIA's cards.
const TOOLKIT: &str =
    "https://docs.nvidia.com/datacenter/cloud-native/container-toolkit/latest/install-guide.html";

/// Lists the cards' devices in Docker's Linux, whose `/dev` is at `/there`: each one's path, the
/// group that may use it, and its maker, if it says.
const LOOK: &str = r#"for there in /there/dxg /there/nvidiactl /there/kfd /there/dri/renderD*; do
  [ -c "$there" ] || continue
  maker=$(cat "/sys/class/drm/${there##*/}/device/vendor" 2>/dev/null)
  echo "/dev${there#/there} $(stat -c %g "$there") $maker"
done"#;

/// Names the cards the box has: NVIDIA's by name, any other's by its device.
const NAMES: &str = "nvidia-smi --query-gpu=name --format=csv,noheader 2>/dev/null \
                     || ls -d /dev/dxg /dev/kfd /dev/dri/renderD* 2>/dev/null";

/// The graphics cards Docker's Linux has.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Cards {
    /// Windows' cards, of any maker.
    windows: bool,
    /// NVIDIA's, on Linux.
    nvidia: bool,
    /// The devices of other makers' cards, on Linux.
    devices: Vec<String>,
    /// The groups that may use those.
    groups: BTreeSet<String>,
}

impl Cards {
    /// The cards here. The box's image looks, in a container that sees the names of Docker's
    /// Linux's devices, and can open none of them.
    pub(super) fn here() -> Self {
        let look = [
            "docker",
            "run",
            "-i",
            "--rm",
            "--pull",
            "never",
            "--network",
            "none",
            "--cap-drop",
            "ALL",
            "-v",
            "/dev:/there:ro",
            "--entrypoint",
            "sh",
            IMAGE,
        ];
        // As its input: a script's quotes don't all survive Windows' command lines.
        Self::listed(&sh_input(&look, Some(LOOK)).stdout)
    }

    /// The cards in what [`LOOK`] says.
    fn listed(text: &str) -> Self {
        let mut cards = Self::default();
        for line in text.lines() {
            let mut words = line.split_whitespace();
            let (Some(device), Some(group)) = (words.next(), words.next()) else {
                continue;
            };
            match device {
                "/dev/dxg" => cards.windows = true,
                "/dev/nvidiactl" => cards.nvidia = true,
                // NVIDIA's need its own driver's libraries too, which its toolkit brings.
                _ if words.next() == Some(NVIDIA) => {}
                _ => {
                    cards.devices.push(device.to_string());
                    if group != "0" {
                        cards.groups.insert(group.to_string());
                    }
                }
            }
        }
        cards
    }

    /// Whether there are none.
    pub(super) fn none(&self) -> bool {
        *self == Self::default()
    }

    /// Docker's flags that give the box these cards.
    pub(super) fn flags(&self) -> Vec<String> {
        let mut flags = Vec::new();
        let mut add = |flag: &str, value: String| flags.extend([flag.to_string(), value]);
        if self.windows {
            add("--device", "/dev/dxg".into());
            let drivers = format!("type=bind,source={WSL_DRIVERS},target={WSL_DRIVERS},readonly");
            add("--mount", drivers);
            // Mesa would draw OpenGL on the card by itself, and with no screen in the box, bring
            // each frame back: slower for small scenes, and an older OpenGL. So the processor
            // draws, as without a card, until an agent sets this to `d3d12`.
            add("-e", "GALLIUM_DRIVER=llvmpipe".into());
        }
        for device in &self.devices {
            add("--device", device.clone());
        }
        for group in &self.groups {
            add("--group-add", group.clone());
        }
        if self.nvidia {
            add("--gpus", "all".into());
            // Drawing and video too: by itself, it brings only what computing needs.
            add("-e", "NVIDIA_DRIVER_CAPABILITIES=all".into());
        }
        flags
    }

    /// What to do about these cards when Docker doesn't share them, saying `why`.
    pub(super) fn unshared(&self, why: &str) -> String {
        if self.nvidia {
            return format!(
                "The box runs without your graphics card: Docker shares an NVIDIA one with \
                 NVIDIA's Container Toolkit. Install it ({TOOLKIT}), then run `openherd update`."
            );
        }
        format!("The box runs without your graphics card, as Docker didn't share it: {why}")
    }
}

/// What the running box's cards are, or None when it has none.
pub(super) fn in_the_box() -> Option<String> {
    let names = in_box(&["sh", "-c", NAMES], None).stdout;
    let names: Vec<&str> = names.lines().map(str::trim).collect();
    (!names.is_empty()).then(|| names.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(listed: &str) -> String {
        Cards::listed(listed).flags().join(" ")
    }

    #[test]
    fn windows_cards_are_one_device_and_a_folder_of_drivers_nothing_can_change() {
        assert_eq!(
            flags("/dev/dxg 0 \n"),
            "--device /dev/dxg --mount \
             type=bind,source=/usr/lib/wsl,target=/usr/lib/wsl,readonly -e \
             GALLIUM_DRIVER=llvmpipe"
        );
    }

    #[test]
    fn amds_and_intels_come_with_the_groups_that_may_use_them() {
        assert_eq!(
            flags("/dev/kfd 992 \n/dev/dri/renderD128 992 0x1002\n/dev/dri/renderD129 44 0x8086\n"),
            "--device /dev/kfd --device /dev/dri/renderD128 --device /dev/dri/renderD129 \
             --group-add 44 --group-add 992"
        );
        // Root's group is no way in: the agent isn't in it.
        assert_eq!(flags("/dev/kfd 0 \n"), "--device /dev/kfd");
    }

    #[test]
    fn nvidias_on_linux_come_by_its_toolkit_only() {
        let nvidia = "/dev/nvidiactl 0 \n/dev/dri/renderD128 992 0x10de\n";
        assert_eq!(
            flags(nvidia),
            "--gpus all -e NVIDIA_DRIVER_CAPABILITIES=all"
        );
        let said = Cards::listed(nvidia).unshared("no known GPU vendor found");
        assert!(
            said.contains(TOOLKIT) && said.contains("openherd update"),
            "{said}"
        );
        // Beside the processor's own graphics, each its own way.
        assert_eq!(
            flags(&format!("{nvidia}/dev/dri/renderD129 992 0x8086\n")),
            "--device /dev/dri/renderD129 --group-add 992 --gpus all -e \
             NVIDIA_DRIVER_CAPABILITIES=all"
        );
    }

    #[test]
    fn a_computer_with_no_card_gives_the_box_none() {
        for nothing in ["", "\n", "/dev/dri/renderD128 992 0x10de\n"] {
            assert!(Cards::listed(nothing).none(), "{nothing:?}");
            assert_eq!(flags(nothing), "");
        }
    }
}
