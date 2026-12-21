/// (group id, executable name prefixes) shown in the GUI.
pub(super) const GROUPS: &[(&str, &[&str])] = &[
    (
        "desktop",
        &[
            "kwin",
            "plasmashell",
            "krunner",
            "kded",
            "ksmserver",
            "kscreen",
            "kglobalaccel",
            "gnome-shell",
            "mutter",
            "xwayland",
            "xorg",
            "sway",
            "hyprland",
            "cosmic-",
            "niri",
            "xdg-desktop-portal",
            "polkit",
        ],
    ),
    (
        "session",
        &[
            "systemd",
            "sddm",
            "gdm",
            "startplasma",
            "dbus",
            "at-spi",
            "ssh-agent",
            "gpg-agent",
            "ksecretd",
        ],
    ),
    ("audio", &["pipewire", "wireplumber", "pulseaudio"]),
    (
        "network",
        &[
            "networkmanager",
            "nm-applet",
            "iwd",
            "wpa_supplicant",
            "tailscaled",
            "connmand",
            "bluetoothd",
        ],
    ),
    (
        "launchers",
        &[
            "steam",
            "lutris",
            "wine",
            "proton",
            "pressure-vessel",
            "umu-",
            "gamescope",
        ],
    ),
    (
        "optimizer",
        &["dynamic-vram-optimizer", "dynamic_vram_optimizer"],
    ),
];

pub(super) fn critical_name(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    GROUPS
        .iter()
        .filter(|(group, _)| *group != "launchers")
        .find(|(_, prefixes)| prefixes.iter().any(|p| name.starts_with(p)))
        .map(|(group, _)| *group)
}

/// Units that are part of the session, the system or the hardware stack.
pub(super) fn critical_unit(unit: &str) -> bool {
    let name = unit.to_ascii_lowercase();
    critical_name(&name).is_some()
        || [
            "plasma-",
            "user@",
            "session-",
            "display-manager",
            "getty",
            "udisks",
            "upower",
            "accounts-daemon",
            "rtkit",
            "nvidia-",
            "power-profiles",
            "thermald",
            "avahi",
            "bluetooth",
            "logind",
            "journald",
            "udev",
            "xdg-",
            "obex",
            "geoclue",
            "colord",
            "gvfs",
            "tracker",
            "baloo",
            "kwallet",
            "gcr-",
            "gnome-keyring",
            "network",
            "wpa_",
            "iwd",
            "firewalld",
            "nftables",
            "sshd",
            "cups",
            "polkit",
            "dbus",
            "pipewire",
            "wireplumber",
            "pulseaudio",
            "pam",
            "cron",
            "chronyd",
            "ntp",
        ]
        .iter()
        .any(|p| name.starts_with(p))
}

pub(crate) fn valid_unit(name: &str) -> bool {
    (9..=256).contains(&name.len())
        && name.ends_with(".service")
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'.' | b'@' | b'-'))
}

/// Additional limits for requests crossing the privilege boundary.
pub(crate) fn eligible(unit: &str) -> bool {
    valid_unit(unit)
        && unit.len() <= 255
        && !unit.ends_with("@.service")
        && !unit.starts_with("dvo-")
        && !critical_unit(unit)
}
