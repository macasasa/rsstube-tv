//! Channels suggested on the first run, so someone can try the app without having to
//! type a link with a controller first. IDs, not handles: handles can be renamed.
//! The list (`starter-channels.json`, beside this file) is the iOS app's verified one.

use std::sync::LazyLock;

use serde::Deserialize;

use super::rules::shuffled;

#[derive(Debug, Clone, Deserialize)]
pub struct Group {
    pub id: String,
    pub countries: Vec<String>,
    pub languages: Vec<String>,
    #[serde(rename = "neverIn")]
    pub never_in: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Channel {
    #[serde(rename = "channelID")]
    pub channel_id: String,
    pub name: String,
    pub topic: String,
    pub group: String,
    #[serde(rename = "neverIn")]
    pub never_in: Vec<String>,
}

#[derive(Deserialize)]
struct List { groups: Vec<Group>, channels: Vec<Channel> }

static LIST: LazyLock<List> = LazyLock::new(|| serde_json::from_str(include_str!("starter-channels.json")).expect("the starter list"));

pub fn all() -> &'static [Channel] { &LIST.channels }
pub fn groups() -> &'static [Group] { &LIST.groups }

/// As many as fit the screen without scrolling.
pub const SHOWN_COUNT: usize = 12;
/// The rest are worldwide, so nobody gets only one country's channels.
const MAX_LOCAL: usize = 8;

/// The channels for someone in `country` reading `language`, theirs first, different
/// on each first run so no channel gets the top spot for good. A language only counts
/// where it isn't political (`never_in`): suggesting the wrong country's channels is
/// worse than suggesting worldwide ones.
pub fn suggestions(country: Option<&str>, language: Option<&str>, random: &mut dyn FnMut() -> f64) -> Vec<Channel> {
    let has = |list: &[String], value: Option<&str>| value.is_some_and(|value| list.iter().any(|other| other == value));
    let matching: Vec<&str> = groups().iter()
        .filter(|group| !has(&group.never_in, country) && (has(&group.countries, country) || has(&group.languages, language)))
        .map(|group| group.id.as_str()).collect();
    let allowed: Vec<&Channel> = all().iter().filter(|channel| !has(&channel.never_in, country)).collect();
    let local: Vec<&Channel> = allowed.iter().copied().filter(|channel| matching.contains(&channel.group.as_str())).collect();
    let worldwide: Vec<&Channel> = allowed.iter().copied().filter(|channel| channel.group == "global").collect();
    // Shuffled in this order, local first, as the other apps draw their numbers.
    let local = shuffled(&local, random);
    let worldwide = shuffled(&worldwide, random);
    local.into_iter().take(MAX_LOCAL).chain(worldwide).take(SHOWN_COUNT).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ids::is_channel_id;
    use crate::core::rules::random;
    use std::collections::HashSet;

    #[test]
    fn theirs_first_worldwide_always_never_the_wrong_country() {
        assert_eq!(all().iter().map(|channel| &channel.channel_id).collect::<HashSet<_>>().len(), all().len());
        for channel in all() {
            assert!(is_channel_id(&channel.channel_id), "{}", channel.name);
            assert!(groups().iter().any(|group| group.id == channel.group));
        }
        for (country, language) in [(Some("DE"), Some("de")), (Some("US"), Some("en")), (Some("FI"), Some("fi")), (Some("JP"), Some("ja")), (Some("ZZ"), Some("xx")), (None, None)] {
            let list = suggestions(country, language, &mut random);
            assert_eq!(list.len(), SHOWN_COUNT);
            assert!(list.iter().any(|channel| channel.group == "global"));
            assert_eq!(list.iter().map(|channel| &channel.channel_id).collect::<HashSet<_>>().len(), SHOWN_COUNT);
        }
        assert!(suggestions(Some("DE"), Some("de"), &mut random).iter().take(3).all(|channel| channel.group == "de"));
        // A language only counts where it isn't political.
        assert!(suggestions(Some("KR"), Some("ja"), &mut random).iter().all(|channel| channel.group != "ja"));
        assert!(suggestions(Some("GR"), Some("tr"), &mut random).iter().all(|channel| channel.group != "tr"));
    }
}
