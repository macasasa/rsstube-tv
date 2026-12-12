//! A folder's icon, by a name every app that opens the library knows.
//!
//! What is saved is the name, never a drawing: the iPhone draws each with one of its
//! system's symbols, and the TV and the web client with the line drawings here, which
//! are RSSTube's own. The names are saved and shared, so one is never renamed or
//! removed; a new one goes at the end of its group. A name this version doesn't know
//! (a later one added it) shows as the plain folder and is kept as it was written.
//!
//! Folders are names on channels, with no record of their own, so their icons are a
//! profile setting: folder name to icon name. The plain folder is no entry at all.

use std::collections::BTreeMap;

/// What a folder shows until one is chosen, and for a name nobody here knows.
pub const STANDARD: &str = "folder";

/// Every icon: its saved name and its drawing, a path on a 24 by 24 grid drawn as a
/// line. In groups, in the order a picker shows them.
pub const GROUPS: [(&str, &[(&str, &str)]); 6] = [
    ("Marks", &[
        ("folder", "M3 6h6l2 2h10v11H3z"),
        ("star", "M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9L12 16.9l-5.2 2.8 1-5.9L3.5 9.7l5.9-.8z"),
        ("heart", "M12 20s-7.5-4.6-7.5-10A4.2 4.2 0 0112 7.5 4.2 4.2 0 0119.5 10c0 5.4-7.5 10-7.5 10z"),
        ("bookmark", "M6 3h12v18l-6-4-6 4z"),
        ("flag", "M5 21V4M5 5h13l-3 4.5 3 4.5H5"),
        ("bolt", "M13 2L5 13.5h6L10 22l9-12h-6z"),
        ("flame", "M12 21a6.5 6.5 0 006.5-6.5c0-3-2-5-3-7.5-1.5 1-2 2.5-2 3.5C12 8 11.5 5 9 3c.3 3-3.5 5.5-3.5 11.5A6.5 6.5 0 0012 21z"),
        ("clock", "M12 21a9 9 0 100-18 9 9 0 000 18zM12 7v5l3 2"),
    ]),
    ("Watching and Listening", &[
        ("music", "M9 18V5l11-2v13M9 18a3 3 0 11-6 0 3 3 0 016 0zM20 16a3 3 0 11-6 0 3 3 0 016 0z"),
        ("headphones", "M4 14v-2a8 8 0 0116 0v2M4 14h3v6H5a1 1 0 01-1-1zM20 14h-3v6h2a1 1 0 001-1z"),
        ("microphone", "M12 3a3 3 0 00-3 3v5a3 3 0 006 0V6a3 3 0 00-3-3zM6 11a6 6 0 0012 0M12 17v4M9 21h6"),
        ("film", "M4 4h16v16H4zM8 4v16M16 4v16M4 8h4M4 12h4M4 16h4M16 8h4M16 12h4M16 16h4"),
        ("tv", "M3 6h18v11H3zM8 21h8M12 17v4"),
        ("games", "M7 8h10a4 4 0 014 4v2a3 3 0 01-5.5 1.7L14.5 14h-5l-1 1.7A3 3 0 013 14v-2a4 4 0 014-4zM7 10.5v3M5.5 12h3M16 11h.01M18 13h.01"),
        ("live", "M12 14a2 2 0 100-4 2 2 0 000 4zM7.8 16.2a6 6 0 010-8.4M16.2 7.8a6 6 0 010 8.4M5 19a10 10 0 010-14M19 5a10 10 0 010 14"),
        ("camera", "M4 8h3l2-3h6l2 3h3v11H4zM12 16.5a3.5 3.5 0 100-7 3.5 3.5 0 000 7z"),
    ]),
    ("Knowing", &[
        ("news", "M4 5h13v14H6a2 2 0 01-2-2zM17 9h3v8a2 2 0 01-2 2M7 9h7M7 12.5h7M7 16h4"),
        ("book", "M12 6c-2-1.5-5-2-8-1.5v13c3-.5 6 0 8 1.5 2-1.5 5-2 8-1.5v-13c-3-.5-6 0-8 1.5zM12 6v13"),
        ("learning", "M2 9l10-5 10 5-10 5zM6 11.5V16c2 2 10 2 12 0v-4.5M22 9v6"),
        ("science", "M12 13a1 1 0 100-2 1 1 0 000 2zM12 3c2.5 0 4.5 4 4.5 9s-2 9-4.5 9-4.5-4-4.5-9 2-9 4.5-9zM3 12c0-2.5 4-4.5 9-4.5s9 2 9 4.5-4 4.5-9 4.5-9-2-9-4.5z"),
        ("lab", "M9 3h6M10 3v6l-5 9.5A1.5 1.5 0 006.3 21h11.4a1.5 1.5 0 001.3-2.5L14 9V3M7.5 15h9"),
        ("space", "M12 3c3 2 4.5 5.5 4.5 9.5l-2 3.5h-5l-2-3.5C7.5 8.5 9 5 12 3zM12 11a1.5 1.5 0 100-3 1.5 1.5 0 000 3zM7.5 13L5 16v3l3-1.5M16.5 13l2.5 3v3l-3-1.5M10.5 19v2M13.5 19v2"),
        ("history", "M6 3h12M6 21h12M7 3v4l5 5 5-5V3M7 21v-4l5-5 5 5v4"),
        ("languages", "M4 5h11v8H9l-3 3v-3H4zM12 16v2h4l3 3v-3h1V10h-2"),
        ("ideas", "M9 18h6M10 21h4M12 3a6 6 0 00-3.5 10.9c.5.4 1 1.1 1 2.1h5c0-1 .5-1.7 1-2.1A6 6 0 0012 3z"),
        ("tech", "M7 7h10v10H7zM10 3v4M14 3v4M10 17v4M14 17v4M3 10h4M3 14h4M17 10h4M17 14h4"),
        ("code", "M8 7l-5 5 5 5M16 7l5 5-5 5M13.5 5l-3 14"),
    ]),
    ("Living", &[
        ("home", "M3 11l9-7 9 7M5 9.5V20h14V9.5M10 20v-6h4v6"),
        ("food", "M7 3v7a2 2 0 004 0V3M9 3v18M17 21V3c-2 1-3.5 4-3.5 8H17"),
        ("coffee", "M5 9h11v6a4 4 0 01-4 4H9a4 4 0 01-4-4zM16 10h2a2.5 2.5 0 010 5h-2M8 3v3M12 3v3"),
        ("travel", "M3 13l18-8-6 16-3-7zM12 14l3-3"),
        ("world", "M12 21a9 9 0 100-18 9 9 0 000 18zM3 12h18M12 3c2.5 2.5 3.5 5.5 3.5 9s-1 6.5-3.5 9c-2.5-2.5-3.5-5.5-3.5-9s1-6.5 3.5-9z"),
        ("nature", "M5 19C5 10 10 5 20 4c-.5 9-5 15-13 15zM5 19c2-5 5-8 9-10"),
        ("animals", "M12 12c-2.5 0-5 2.5-5 5 0 1.5 1 2.5 2.5 2.5 1 0 1.5-.5 2.5-.5s1.5.5 2.5.5c1.5 0 2.5-1 2.5-2.5 0-2.5-2.5-5-5-5zM6 11a1.5 2 0 100-4 1.5 2 0 000 4zM18 11a1.5 2 0 100-4 1.5 2 0 000 4zM9.5 7.5a1.5 2 0 100-4 1.5 2 0 000 4zM14.5 7.5a1.5 2 0 100-4 1.5 2 0 000 4z"),
        ("cars", "M5 11l1.5-4.5h11L19 11M3 11h18v6H3zM6 17v2M18 17v2M6.5 14h.01M17.5 14h.01"),
        ("sports", "M12 21a9 9 0 100-18 9 9 0 000 18zM5.5 5.8c3 2.5 3 10 0 12.4M18.5 5.8c-3 2.5-3 10 0 12.4M3 12h18"),
        ("fitness", "M3 9v6M6 6v12M18 6v12M21 9v6M6 12h12"),
        ("health", "M3 12h4l2-5 4 10 2-5h6"),
    ]),
    ("Making", &[
        ("art", "M12 3a9 9 0 000 18c1.5 0 2-1 2-2s-.5-1.5-.5-2.5S14.5 15 16 15h2a3 3 0 003-3c0-5-4-9-9-9zM7.5 12h.01M9 8h.01M13 6.5h.01M17 9.5h.01"),
        ("design", "M4 20l1-5L16 4l4 4L9 19zM14 6l4 4M4 20h16"),
        ("tools", "M14 4l6 6-2 2-2-2-9.5 9.5a1.8 1.8 0 01-2.5-2.5L13.5 7.5l-2-2z"),
        ("fashion", "M8 4l-5 3 2 4 2-1v10h10V10l2 1 2-4-5-3a4 4 0 01-8 0z"),
        ("beauty", "M10 4l1.5 4.5L16 10l-4.5 1.5L10 16l-1.5-4.5L4 10l4.5-1.5zM18 14l.8 2.2L21 17l-2.2.8L18 20l-.8-2.2L15 17l2.2-.8z"),
    ]),
    ("People and Money", &[
        ("people", "M9 11a3.5 3.5 0 100-7 3.5 3.5 0 000 7zM2.5 20c0-3.5 3-6 6.5-6s6.5 2.5 6.5 6M16 4.5a3.5 3.5 0 010 6.5M18 14.5c2 .8 3.5 2.8 3.5 5.5"),
        ("kids", "M12 15a6 6 0 100-12 6 6 0 000 12zM12 15l-1 2h2zM12 17c0 2-2 2-2 4"),
        ("fun", "M12 21a9 9 0 100-18 9 9 0 000 18zM8 14c1 2 2.5 3 4 3s3-1 4-3M9 9.5h.01M15 9.5h.01"),
        ("money", "M12 21a9 9 0 100-18 9 9 0 000 18zM14.5 9c-.5-1-1.5-1.5-2.5-1.5-1.5 0-2.5.8-2.5 2s1 1.8 2.5 2.2 2.5 1 2.5 2.2-1 2-2.5 2c-1.2 0-2.2-.5-2.7-1.5M12 6v1.5M12 16.5V18"),
        ("work", "M3 8h18v11H3zM9 8V5h6v3M3 13h18"),
        ("shopping", "M5 8h14l-1 13H6zM9 8V6a3 3 0 016 0v2"),
        ("puzzles", "M4 8h4a2 2 0 114 0h4v4a2 2 0 110 4v4h-4a2 2 0 10-4 0H4z"),
    ]),
];

/// A folder's icons as kept: folder name to icon name.
pub type Icons = BTreeMap<String, String>;

/// Sets `folder`'s icon. The plain folder, or none, is no entry.
pub fn set(icons: &mut Icons, folder: &str, icon: Option<&str>) {
    match icon.map(str::trim).filter(|icon| !icon.is_empty() && *icon != STANDARD) {
        Some(icon) => { icons.insert(folder.to_string(), icon.to_string()); }
        None => { icons.remove(folder); }
    }
}

/// A folder was renamed: its icon goes with it. Merged into a folder that was already
/// there (`merging`), that folder keeps its own and this one's is dropped.
pub fn moved(icons: &mut Icons, from: &str, to: &str, merging: bool) {
    if from == to { return; }
    let icon = icons.remove(from);
    if merging { return; }
    match icon {
        Some(icon) => { icons.insert(to.to_string(), icon); }
        None => { icons.remove(to); }
    }
}

/// What a client may write as a profile's icons: text to text, and no more than a
/// library could hold. An entry for the plain folder is dropped; a name this version
/// doesn't know is kept as written.
pub fn cleaned(value: &serde_json::Value) -> Option<Icons> {
    let entries = value.as_object()?;
    let mut icons = Icons::new();
    for (folder, icon) in entries.iter().take(1000) {
        let Some(icon) = icon.as_str() else { continue };
        if folder.is_empty() || folder.chars().count() > 300 || icon.chars().count() > 40 { continue; }
        set(&mut icons, folder, Some(icon));
    }
    Some(icons)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn icons(entries: &[(&str, &str)]) -> Icons { entries.iter().map(|(folder, icon)| (folder.to_string(), icon.to_string())).collect() }

    /// The names are saved in every library and read by the iPhone: one renamed or
    /// removed here would turn that icon back into a plain folder everywhere.
    #[test]
    fn the_saved_names_never_change() {
        let names: Vec<&str> = GROUPS.iter().flat_map(|(_, group)| group.iter().map(|(name, _)| *name)).collect();
        assert_eq!(names, [
            "folder", "star", "heart", "bookmark", "flag", "bolt", "flame", "clock",
            "music", "headphones", "microphone", "film", "tv", "games", "live", "camera",
            "news", "book", "learning", "science", "lab", "space", "history", "languages", "ideas",
            "tech", "code",
            "home", "food", "coffee", "travel", "world", "nature", "animals", "cars", "sports", "fitness", "health",
            "art", "design", "tools", "fashion", "beauty",
            "people", "kids", "fun", "money", "work", "shopping", "puzzles"
        ]);
        assert_eq!(names[0], STANDARD);
    }

    /// Each has a drawing of its own, made only of what a path may hold.
    #[test]
    fn every_icon_has_its_own_drawing() {
        let drawings: Vec<&str> = GROUPS.iter().flat_map(|(_, group)| group.iter().map(|(_, path)| *path)).collect();
        for path in &drawings {
            assert!(path.starts_with('M') && path.len() > 10, "{path}");
            assert!(path.chars().all(|character| "MmLlHhVvCcSsAaZz0123456789.- ".contains(character)), "{path}");
        }
        let mut unique = drawings.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), drawings.len());
    }

    #[test]
    fn an_icon_is_kept_by_name_and_the_plain_folder_is_no_entry() {
        let mut kept = Icons::new();
        set(&mut kept, "Music", Some("music"));
        set(&mut kept, "Daily News", Some("news"));
        assert_eq!(kept, icons(&[("Daily News", "news"), ("Music", "music")]));
        // The plain folder, or nothing, takes the entry away; for a folder that has none it changes nothing.
        set(&mut kept, "Music", Some("folder"));
        set(&mut kept, "Daily News", None);
        set(&mut kept, "Other", Some("folder"));
        assert!(kept.is_empty());
        // A name from a later version is kept as it was written.
        set(&mut kept, "Later", Some("hologram"));
        assert_eq!(kept, icons(&[("Later", "hologram")]));
    }

    #[test]
    fn the_icon_follows_a_rename_and_a_folder_merged_into_keeps_its_own() {
        let mut kept = icons(&[("Games", "games")]);
        moved(&mut kept, "Games", "Gaming", false);
        assert_eq!(kept, icons(&[("Gaming", "games")]));
        // A folder without one takes the place of nothing.
        moved(&mut kept, "News", "Gaming", false);
        assert!(kept.is_empty());
        moved(&mut kept, "Same", "Same", false);
        assert!(kept.is_empty());
        // Merged into one that is there: that one keeps its own, plain or not.
        let mut kept = icons(&[("Games", "games"), ("Fun", "fun"), ("Tech", "tech")]);
        moved(&mut kept, "Games", "Fun", true);
        assert_eq!(kept, icons(&[("Fun", "fun"), ("Tech", "tech")]));
        moved(&mut kept, "Tech", "Plain", true);
        assert_eq!(kept, icons(&[("Fun", "fun")]));
    }

    #[test]
    fn what_a_client_writes_is_text_to_text() {
        assert_eq!(cleaned(&json!({ "Music": "music", "Plain": "folder", "Later": "hologram", "Wrong": 3, "": "star", "Long": "x".repeat(41) })),
            Some(icons(&[("Later", "hologram"), ("Music", "music")])));
        assert_eq!(cleaned(&json!({})), Some(Icons::new()));
        assert_eq!(cleaned(&json!(["music"])), None);
        assert_eq!(cleaned(&json!("music")), None);
    }
}
