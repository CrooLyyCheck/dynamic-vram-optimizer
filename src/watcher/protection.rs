//! Built-in protection that no ordinary rule can override, plus the
//! dynamic part: VIP trees, other users and streaming in Auto Streaming.
use super::{detection::Detected, services::Unit, Effective, Process};
use serde::Serialize;
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;

pub(super) use super::unit_policy::{critical_name, critical_unit, GROUPS};

/// Streaming and remote desktop components protected by Auto Streaming.
pub(super) const STREAMING: &[&str] = &[
    "sunshine",
    "moonlight",
    "parsec",
    "obs",
    "steamlink",
    "rustdesk",
    "anydesk",
    "wayvnc",
    "krfb",
    "krdp",
    "gnome-remote-desktop",
    "xrdp",
    "chiaki",
    "greenlight",
    "nxserver",
    "nxnode",
    "apollo",
];

pub(super) fn streaming(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.trim_end_matches(".service");
    STREAMING.iter().any(|s| {
        name == *s || name.starts_with(&format!("{s}-")) || name.starts_with(&format!("{s}d"))
    })
}

/// Why a stop rule must not act on this unit right now.
pub(super) fn service_reason(
    unit: &Unit,
    effective: &Effective,
    vip_units: &HashSet<String>,
) -> Option<&'static str> {
    if critical_unit(&unit.name) {
        Some("critical")
    } else if vip_units.contains(&unit.key()) {
        Some("vipTree")
    } else if effective.spec.streaming && streaming(&unit.name) {
        Some("streaming")
    } else if effective.excepted(&unit.name) || effective.excepted(&unit.display()) {
        Some("exception")
    } else {
        None
    }
}

pub(super) fn other_user(pid: u32) -> bool {
    // SAFETY: geteuid has no arguments or preconditions.
    let uid = unsafe { libc::geteuid() };
    std::fs::metadata(format!("/proc/{pid}")).is_ok_and(|m| m.uid() != uid)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Group {
    pub(crate) id: &'static str,
    pub(crate) names: Vec<&'static str>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Dynamic {
    pub(crate) name: String,
    pub(crate) reason: &'static str,
    pub(crate) pid: Option<u32>,
}

#[derive(Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    pub(crate) builtin: Vec<Group>,
    pub(crate) streaming: Vec<&'static str>,
    pub(crate) dynamic: Vec<Dynamic>,
    pub(crate) exceptions: Vec<String>,
}

pub(super) fn view(effective: &Effective, found: &Detected, rows: &[Process]) -> View {
    let mut dynamic = Vec::new();
    let mut seen = HashSet::new();
    for vip in found.vips.iter().filter(|v| v.triggers) {
        if seen.insert(vip.name.clone()) {
            dynamic.push(Dynamic {
                name: format!("{} · {} proc.", vip.name, vip.pids.len()),
                reason: "vipTree",
                pid: vip.pids.first().copied(),
            });
        }
    }
    for row in rows.iter().filter(|r| r.status != "stopped") {
        let unit = row
            .unit
            .as_deref()
            .and_then(|u| u.split_once(':'))
            .map(|(_, u)| u);
        let reason = if other_user(row.pid) {
            Some("otherUser")
        } else if effective.spec.streaming && (streaming(&row.name) || unit.is_some_and(streaming))
        {
            Some("streaming")
        } else {
            None
        };
        if let Some(reason) = reason {
            if seen.insert(format!("{}:{}", row.name, reason)) {
                dynamic.push(Dynamic {
                    name: row.name.clone(),
                    reason,
                    pid: Some(row.pid),
                });
            }
        }
    }
    if effective.spec.streaming {
        for (pid, entry) in &found.table.entries {
            let name = entry
                .path
                .as_deref()
                .map(super::basename)
                .unwrap_or_default();
            if !name.is_empty() && streaming(name) && seen.insert(format!("{name}:streaming")) {
                dynamic.push(Dynamic {
                    name: name.into(),
                    reason: "streaming",
                    pid: Some(*pid),
                });
            }
        }
    }
    View {
        builtin: GROUPS
            .iter()
            .map(|(id, names)| Group {
                id,
                names: names.to_vec(),
            })
            .collect(),
        streaming: if effective.spec.streaming {
            STREAMING.to_vec()
        } else {
            Vec::new()
        },
        dynamic,
        exceptions: effective.exceptions.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_and_session_units_are_never_stoppable() {
        for unit in [
            "plasma-kwin_wayland.service",
            "plasma-plasmashell.service",
            "dbus-broker.service",
            "pipewire.service",
            "wireplumber.service",
            "xdg-desktop-portal-kde.service",
            "NetworkManager.service",
            "systemd-logind.service",
            "user@1000.service",
        ] {
            assert!(critical_unit(unit), "{unit}");
        }
        for unit in ["plasmazones.service", "sunshine.service", "ollama.service"] {
            assert!(!critical_unit(unit), "{unit}");
        }
        assert!(streaming("sunshine") && streaming("sunshine-prelogin.service"));
        assert!(streaming("moonlight") && streaming("parsecd") && streaming("obs"));
        assert!(!streaming("observer") && !streaming("firefox"));
    }
}
