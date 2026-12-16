//! The Activity screen: what is being done now, what needs someone, what waits and what
//! is there, the last two a group per playlist, so a hundred videos are a few lines.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

/// A playlist and the videos in it, in its order.
pub struct List { pub id: String, pub name: String, pub is_music: bool, pub videos: Vec<String> }

/// `videos` as `Downloads::list` gives them. A video of several playlists is in the first
/// one; one of none is in a last group without a name.
pub fn organise(videos: &[Value], lists: &[List]) -> Value {
    let mut home: HashMap<&str, (usize, usize)> = HashMap::new();
    for (at, list) in lists.iter().enumerate() { for (place, id) in list.videos.iter().enumerate() { home.entry(id).or_insert((at, place)); } }
    let none = (lists.len(), usize::MAX);
    let home_of = |video: &Value| video["videoID"].as_str().and_then(|id| home.get(id)).copied().unwrap_or(none);
    let is = |video: &Value, states: &[&str]| video["state"].as_str().is_some_and(|state| states.contains(&state));
    let pick = |states: &[&str]| -> Vec<Value> { videos.iter().filter(|video| is(video, states)).cloned().collect() };

    let mut there: HashMap<usize, usize> = HashMap::new();
    let mut total: HashMap<usize, usize> = HashMap::new();
    for video in videos { let (at, _) = home_of(video); *total.entry(at).or_default() += 1; if is(video, &["onServer"]) { *there.entry(at).or_default() += 1; } }

    // Groups in the order of their first video, so what comes next is on top; the videos of
    // what is there in the playlist's own order.
    let grouped = |state: &str| -> Vec<Value> {
        let (mut order, mut members): (Vec<usize>, HashMap<usize, Vec<&Value>>) = (Vec::new(), HashMap::new());
        for video in videos.iter().filter(|video| is(video, &[state])) {
            let (at, _) = home_of(video);
            members.entry(at).or_insert_with(|| { order.push(at); Vec::new() }).push(video);
        }
        order.sort_by_key(|at| *at == lists.len());
        order.into_iter().map(|at| {
            let mut own = members.remove(&at).unwrap_or_default();
            if state == "onServer" { own.sort_by_key(|video| home_of(video).1); }
            let list = lists.get(at);
            json!({ "id": list.map(|list| &list.id), "name": list.map(|list| &list.name), "isMusic": list.is_some_and(|list| list.is_music),
                "there": there.get(&at).copied().unwrap_or(0), "total": total.get(&at).copied().unwrap_or(0),
                "size": own.iter().filter_map(|video| video["size"].as_i64()).sum::<i64>(), "videos": own })
        }).collect()
    };
    json!({ "now": pick(&["downloading"]), "attention": pick(&["failed", "missing"]), "waiting": grouped("waiting"), "there": grouped("onServer") })
}

/// Those of `videos` that can be asked for again by whoever keeps them.
pub fn to_try_again(videos: &[Value]) -> Vec<String> {
    let mut seen = HashSet::new();
    videos.iter().filter(|video| video["isKept"] == true && matches!(video["state"].as_str(), Some("failed" | "missing"))).filter_map(|video| video["videoID"].as_str()).filter(|id| seen.insert(*id)).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(id: &str, state: &str) -> Value { json!({ "videoID": id, "state": state, "size": if state == "onServer" { 10 } else { 0 }, "isKept": id != "other" }) }
    fn list(id: &str, videos: &[&str]) -> List { List { id: id.into(), name: format!("List {id}"), is_music: true, videos: videos.iter().map(|id| id.to_string()).collect() } }
    fn ids(videos: &Value) -> Vec<&str> { videos.as_array().unwrap().iter().map(|video| video["videoID"].as_str().unwrap()).collect() }

    #[test]
    fn a_playlist_is_one_line_and_what_needs_someone_stands_out() {
        let videos = [video("now", "downloading"), video("b2", "waiting"), video("lone", "waiting"), video("a1", "waiting"), video("bad", "failed"), video("lost", "missing"), video("a3", "onServer"), video("a2", "onServer"), video("other", "failed")];
        let lists = [list("a", &["a1", "a2", "a3", "bad"]), list("b", &["b2", "a2"]), list("empty", &[])];
        let shown = organise(&videos, &lists);
        assert_eq!((ids(&shown["now"]), ids(&shown["attention"])), (vec!["now"], vec!["bad", "lost", "other"]));
        let waiting = shown["waiting"].as_array().unwrap();
        assert_eq!(waiting.iter().map(|group| group["name"].as_str()).collect::<Vec<_>>(), [Some("List b"), Some("List a"), None], "what comes next on top, the ones of no list last");
        assert_eq!((&waiting[1]["there"], &waiting[1]["total"]), (&json!(2), &json!(4)));
        let there = shown["there"].as_array().unwrap();
        assert_eq!((there.len(), ids(&there[0]["videos"]), &there[0]["size"], &there[0]["isMusic"]), (1, vec!["a2", "a3"], &json!(20), &json!(true)), "in the first list that has it, in its order");
        assert_eq!(to_try_again(&videos), ["bad", "lost"], "never what only someone else keeps");
    }
}
