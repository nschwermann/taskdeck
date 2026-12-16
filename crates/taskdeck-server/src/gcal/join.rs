//! Finding the link that joins an event's video call.
//!
//! In order of trust:
//! 1. `hangoutLink`, the Google Meet link Google itself attached;
//! 2. a `video` entry point in `conferenceData`, set by Meet or by a
//!    conferencing add-on such as Zoom's;
//! 3. the first link in the location, then in the description, whose host is
//!    a known meeting service ([`is_meeting_host`]).
//!
//! The first two come from Google's structured fields. The third is free
//! text anyone who invites the person can write, so only links to the
//! meeting services on the list count: a "Join" button must not open an
//! arbitrary site. Every link must be `https`, with no user name or port.
//! The description itself is also passed on as plain text (see
//! [`super::text`]), as text to read; only this link is vetted for a
//! "Join" button.

use axum::http::Uri;

use super::google::Event;

/// The longest join link kept.
const MAX_URL_LEN: usize = 2048;

/// Hosts whose links join a call, matched exactly.
const MEETING_HOSTS: &[&str] = &[
    "zoom.us",
    "meet.google.com",
    "teams.microsoft.com",
    "teams.live.com",
    "whereby.com",
    "around.co",
    "meet.comeet.co",
    "meet.jit.si",
    "meet.goto.com",
    "app.gotomeeting.com",
    "global.gotomeeting.com",
    "app.chime.aws",
    "bluejeans.com",
    "join.skype.com",
];

/// Domains whose subdomains host calls (`us02web.zoom.us`, `acme.webex.com`).
const MEETING_DOMAINS: &[&str] = &["zoom.us", "webex.com"];

/// The link that joins `event`'s call, if it has one.
pub fn join_url(event: &Event) -> Option<String> {
    if let Some(link) = event.hangout_link.as_deref().and_then(https_url) {
        return Some(link.0);
    }
    let video = event
        .conference_data
        .iter()
        .flat_map(|data| &data.entry_points)
        .filter(|entry| entry.entry_point_type.as_deref() == Some("video"))
        .find_map(|entry| entry.uri.as_deref().and_then(https_url));
    if let Some((link, _)) = video {
        return Some(link);
    }
    [event.location.as_deref(), event.description.as_deref()]
        .into_iter()
        .flatten()
        .find_map(meeting_link_in)
}

/// The first `https` link in `text` to a known meeting host.
fn meeting_link_in(text: &str) -> Option<String> {
    candidates(text)
        .filter_map(|candidate| https_url(&candidate))
        .find(|(_, host)| is_meeting_host(host))
        .map(|(link, _)| link)
}

/// Whether `host` (lowercase) is a meeting service on the list.
pub fn is_meeting_host(host: &str) -> bool {
    MEETING_HOSTS.contains(&host)
        || MEETING_DOMAINS.iter().any(|domain| {
            host.strip_suffix(domain)
                .and_then(|rest| rest.strip_suffix('.'))
                .is_some_and(|sub| !sub.is_empty())
        })
}

/// Everything in `text` that starts `https://`, up to the first character
/// that can't be part of a link in prose or HTML, without trailing
/// punctuation, and with `&amp;` read as `&`.
fn candidates(text: &str) -> impl Iterator<Item = String> + '_ {
    let lower = text.to_ascii_lowercase();
    let starts: Vec<usize> = lower.match_indices("https://").map(|(at, _)| at).collect();
    starts.into_iter().map(move |start| {
        let rest = &text[start..];
        let end = rest
            .find(|c: char| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(
                        c,
                        '<' | '>' | '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\' | '^'
                    )
            })
            .unwrap_or(rest.len());
        rest[..end]
            .trim_end_matches(['.', ',', ';', ':', '!', '?'])
            .replace("&amp;", "&")
    })
}

/// `text` as a link, with its lowercase host, if it is an `https` URL with a
/// host and no user name, port or stray characters.
fn https_url(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    if text.is_empty()
        || text.len() > MAX_URL_LEN
        || text.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let uri: Uri = text.parse().ok()?;
    if !uri.scheme_str()?.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = uri.authority()?;
    if authority.as_str().contains(['@', ':']) {
        return None;
    }
    let host = authority.host().to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some((text.to_owned(), host))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gcal::google::{ConferenceData, EntryPoint};

    fn event() -> Event {
        Event {
            id: "e".into(),
            ..Event::default()
        }
    }

    fn entry(kind: &str, uri: &str) -> EntryPoint {
        EntryPoint {
            entry_point_type: Some(kind.into()),
            uri: Some(uri.into()),
        }
    }

    #[test]
    fn google_meet_comes_first() {
        let e = Event {
            hangout_link: Some("https://meet.google.com/abc-defg-hij".into()),
            conference_data: Some(ConferenceData {
                entry_points: vec![entry("video", "https://example.zoom.us/j/1")],
            }),
            location: Some("https://zoom.us/j/2".into()),
            ..event()
        };
        assert_eq!(
            join_url(&e).as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
    }

    #[test]
    fn a_conference_video_entry_point_is_next() {
        let e = Event {
            conference_data: Some(ConferenceData {
                entry_points: vec![
                    entry("phone", "tel:+1-555-0100"),
                    entry("video", "https://us02web.zoom.us/j/123?pwd=x"),
                ],
            }),
            location: Some("https://whereby.com/standup".into()),
            ..event()
        };
        assert_eq!(
            join_url(&e).as_deref(),
            Some("https://us02web.zoom.us/j/123?pwd=x")
        );
    }

    #[test]
    fn free_text_links_count_only_for_meeting_hosts() {
        let e = Event {
            location: Some("Room 4, or https://example.com/not-a-call".into()),
            description: Some(
                "<p>Agenda: https://docs.example.com/a.</p>\
                 <a href=\"https://teams.microsoft.com/l/meetup-join/19%3a?ctx=1&amp;x=2\">Join</a>"
                    .into(),
            ),
            ..event()
        };
        assert_eq!(
            join_url(&e).as_deref(),
            Some("https://teams.microsoft.com/l/meetup-join/19%3a?ctx=1&x=2")
        );

        let in_location = Event {
            location: Some("Zoom: https://zoom.us/j/555, then lunch".into()),
            description: Some("https://meet.google.com/zzz-zzzz-zzz".into()),
            ..event()
        };
        assert_eq!(join_url(&in_location).as_deref(), Some("https://zoom.us/j/555"));
    }

    #[test]
    fn only_https_links_without_tricks_are_kept() {
        for text in [
            "http://zoom.us/j/1",
            "https://zoom.us.evil.example/j/1",
            "https://evilzoom.us/j/1",
            "https://user@zoom.us/j/1",
            "https://zoom.us:8443/j/1",
            "https://webex.com/meet/x",
            "https://whereby.com.example.net/room",
        ] {
            let e = Event {
                description: Some(format!("join {text} now")),
                ..event()
            };
            assert_eq!(join_url(&e), None, "{text}");
        }
        let plain_http = Event {
            hangout_link: Some("http://meet.google.com/abc".into()),
            conference_data: Some(ConferenceData {
                entry_points: vec![entry("video", "javascript:alert(1)")],
            }),
            ..event()
        };
        assert_eq!(join_url(&plain_http), None);
    }

    #[test]
    fn a_recruiting_tools_link_in_the_description_counts() {
        let e = Event {
            description: Some("\nJoin meeting online:\nhttps://meet.comeet.co/route?token=abc123\n".into()),
            ..event()
        };
        assert_eq!(
            join_url(&e).as_deref(),
            Some("https://meet.comeet.co/route?token=abc123")
        );
    }

    #[test]
    fn the_listed_hosts_and_subdomains_match() {
        for host in [
            "zoom.us",
            "us06web.zoom.us",
            "meet.google.com",
            "teams.microsoft.com",
            "teams.live.com",
            "acme.webex.com",
            "whereby.com",
            "around.co",
            "meet.comeet.co",
            "meet.jit.si",
            "meet.goto.com",
            "app.chime.aws",
            "bluejeans.com",
            "join.skype.com",
        ] {
            assert!(is_meeting_host(host), "{host}");
        }
        for host in [
            "google.com",
            "microsoft.com",
            "webex.com",
            "xzoom.us",
            ".zoom.us",
            "around.com",
            "comeet.co",
            "evil.meet.comeet.co",
            "chime.aws",
        ] {
            assert!(!is_meeting_host(host), "{host}");
        }
    }
}
