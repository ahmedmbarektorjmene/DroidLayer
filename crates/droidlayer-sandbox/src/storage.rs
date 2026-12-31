//! Mapping between Android's primary-storage directory names and the host
//! user's normal Linux folders.
//!
//! Android applications keep using the standard Android names (Download,
//! DCIM, Movies, ...), while the raw FUSE storage server and the host file
//! picker broker resolve those names to the user's existing Linux directories.

/// Android primary-storage directory name -> host-home relative directory.
pub struct StorageAlias {
    pub guest: &'static str,
    pub host: &'static str,
}

/// Canonical aliases exposed at the root of /storage/emulated/0.
pub const ALIASES: &[StorageAlias] = &[
    StorageAlias {
        guest: "Alarms",
        host: ".local/share/droidlayer/media/Alarms",
    },
    StorageAlias {
        guest: "Android",
        host: ".local/share/droidlayer/Android",
    },
    StorageAlias {
        guest: "DCIM",
        host: "Pictures/DCIM",
    },
    StorageAlias {
        guest: "Documents",
        host: "Documents",
    },
    StorageAlias {
        guest: "Download",
        host: "Downloads",
    },
    StorageAlias {
        guest: "Movies",
        host: "Videos",
    },
    StorageAlias {
        guest: "Music",
        host: "Music",
    },
    StorageAlias {
        guest: "Notifications",
        host: ".local/share/droidlayer/media/Notifications",
    },
    StorageAlias {
        guest: "Pictures",
        host: "Pictures",
    },
    StorageAlias {
        guest: "Podcasts",
        host: "Music/Podcasts",
    },
    StorageAlias {
        guest: "Recordings",
        host: "Music/Recordings",
    },
    StorageAlias {
        guest: "Ringtones",
        host: ".local/share/droidlayer/media/Ringtones",
    },
];

fn alias_host(guest: &str) -> Option<&'static str> {
    ALIASES
        .iter()
        .find(|alias| alias.guest == guest)
        .map(|alias| alias.host)
}

/// Translate an Android storage-relative path (without the "0/" prefix) to a
/// host-home-relative path. Unknown top-level entries are shared unchanged.
/// Host-side names of mapped targets (Downloads, Videos, .local) are rejected
/// so only the Android directory mapping reaches them.
pub fn guest_to_host_rel(logical: &str) -> Option<String> {
    if logical.is_empty() {
        return Some(String::new());
    }
    let (first, rest) = match logical.split_once('/') {
        Some((first, rest)) => (first, Some(rest)),
        None => (logical, None),
    };
    if let Some(target) = alias_host(first) {
        return Some(match rest {
            Some(rest) => format!("{target}/{rest}"),
            None => target.to_string(),
        });
    }
    if hidden_host_root_name(first) {
        return None;
    }
    Some(logical.to_string())
}

/// Translate a host-home-relative path back to the canonical Android
/// storage-relative path. More specific targets (Pictures/DCIM,
/// Music/Recordings, ...) win over their parent target.
pub fn host_to_guest_rel(host_rel: &str) -> String {
    let mut best: Option<(&str, &str)> = None;
    for alias in ALIASES {
        let target = alias.host;
        let matches = host_rel == target
            || host_rel
                .strip_prefix(target)
                .is_some_and(|rest| rest.starts_with('/'));
        if matches && best.is_none_or(|(_, best_target)| target.len() > best_target.len()) {
            best = Some((alias.guest, target));
        }
    }
    match best {
        Some((guest, target)) if host_rel == target => guest.to_string(),
        Some((guest, target)) => format!("{guest}{}", &host_rel[target.len()..]),
        None => host_rel.to_string(),
    }
}

/// Host root entries that are either legacy Android directories or the target
/// of an alias. They are replaced by the canonical Android view at the primary
/// storage root so names such as Download and Downloads do not appear twice.
pub fn hidden_host_root_name(name: &str) -> bool {
    if ALIASES.iter().any(|alias| alias.guest == name) {
        return true;
    }
    ALIASES.iter().any(|alias| {
        alias.host == name
            || alias
                .host
                .strip_prefix(name)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}
