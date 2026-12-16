//! An event's free text, made fit to show: the description as plain text,
//! the location and guests trimmed and capped.
//!
//! Google keeps a description as whatever its author typed: plain text, or
//! the HTML that Google Calendar's editor and most invitation tools write.
//! [`description`] turns simple HTML into lines (`<br>`, paragraphs and list
//! items become line breaks, links keep their address, other tags are
//! dropped, and the common entities are decoded). It doesn't try to render
//! anything else: the result is text to show, never markup.

use taskdeck_core::api::{AttendeeResponse, CalendarAttendee};

use super::google::Attendee;

/// The longest description passed on, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 8000;
/// The longest location passed on, in characters.
const MAX_LOCATION_CHARS: usize = 1000;
/// The most guests passed on for one event.
pub const MAX_ATTENDEES: usize = 100;
/// The longest name or email address passed on, in characters.
const MAX_NAME_CHARS: usize = 320;

/// Tags whose start and end break the line.
const BLOCK_TAGS: &[&str] = &[
    "p",
    "div",
    "tr",
    "table",
    "ul",
    "ol",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "pre",
    "hr",
    "section",
    "article",
    "header",
    "footer",
];

/// `description` as plain text, at most [`MAX_DESCRIPTION_CHARS`]
/// characters, or `None` if nothing is left.
pub fn description(description: &str) -> Option<String> {
    let text = if looks_like_html(description) {
        html_to_text(description)
    } else {
        description.replace("\r\n", "\n")
    };
    let text = tidy(&text);
    (!text.is_empty()).then(|| cap(text, MAX_DESCRIPTION_CHARS))
}

/// `location` trimmed to one line of at most 1,000 characters, or `None`.
pub fn location(location: &str) -> Option<String> {
    one_line(location, MAX_LOCATION_CHARS)
}

/// The guests worth showing: people, not rooms, with the organiser first and
/// the person next, at most [`MAX_ATTENDEES`].
pub fn attendees(attendees: &[Attendee]) -> Vec<CalendarAttendee> {
    let mut people: Vec<CalendarAttendee> = attendees
        .iter()
        .filter(|a| !a.resource)
        .map(|a| CalendarAttendee {
            name: a
                .display_name
                .as_deref()
                .and_then(|n| one_line(n, MAX_NAME_CHARS)),
            email: a.email.as_deref().and_then(|e| one_line(e, MAX_NAME_CHARS)),
            response: match a.response_status.as_deref() {
                Some("accepted") => AttendeeResponse::Accepted,
                Some("declined") => AttendeeResponse::Declined,
                Some("tentative") => AttendeeResponse::Tentative,
                _ => AttendeeResponse::NeedsAction,
            },
            is_self: a.is_self,
            is_organizer: a.organizer,
        })
        .filter(|a| a.name.is_some() || a.email.is_some())
        .collect();
    // A stable sort keeps Google's order otherwise.
    people.sort_by_key(|a| (!a.is_organizer, !a.is_self));
    people.truncate(MAX_ATTENDEES);
    people
}

/// `text` on one line, with control characters as spaces, trimmed and
/// capped at `max` characters; `None` if empty.
fn one_line(text: &str, max: usize) -> Option<String> {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then(|| cap(line, max))
}

/// `text` cut to `max` characters, ending in `…` if anything was cut.
fn cap(text: String, max: usize) -> String {
    match text.char_indices().nth(max) {
        None => text,
        Some((cut, _)) => {
            let mut short = text[..cut].trim_end().to_owned();
            short.pop();
            short.push('…');
            short
        }
    }
}

/// Whether `text` holds HTML tags, rather than plain text that happens to
/// have a `<` in it.
fn looks_like_html(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "<br", "<p>", "<p ", "<div", "<a ", "<b>", "<i>", "<u>", "<li", "<ul", "<ol", "<span", "</",
    ]
    .iter()
    .any(|tag| lower.contains(tag))
}

/// Simple HTML as text. Source line breaks are spaces, as in a browser.
fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    // The open link's address, and where its text starts in `out`.
    let mut link: Option<(String, usize)> = None;
    let mut skipping: Option<&str> = None;
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        if skipping.is_none() {
            push_text(&mut out, &rest[..lt]);
        }
        let after = &rest[lt + 1..];
        let Some(gt) = after.find('>') else {
            // A `<` that opens nothing is text.
            if skipping.is_none() {
                push_text(&mut out, &rest[lt..]);
            }
            rest = "";
            break;
        };
        let tag = &after[..gt];
        rest = &after[gt + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        if let Some(skipped) = skipping {
            if closing && name == skipped {
                skipping = None;
            }
            continue;
        }
        match name.as_str() {
            "script" | "style" if !closing => {
                skipping = Some(if name == "script" { "script" } else { "style" });
            }
            "br" => out.push('\n'),
            "li" if !closing => {
                line_break(&mut out, 1);
                out.push_str("• ");
            }
            "p" if closing => line_break(&mut out, 2),
            "a" if !closing => link = href(tag).map(|address| (address, out.len())),
            "a" => {
                if let Some((address, start)) = link.take()
                    && !out[start..].contains(&address)
                {
                    out.push_str(" (");
                    out.push_str(&address);
                    out.push(')');
                }
            }
            block if block == "li" || BLOCK_TAGS.contains(&block) => line_break(&mut out, 1),
            _ => {}
        }
    }
    if skipping.is_none() {
        push_text(&mut out, rest);
    }
    out
}

/// Ends `out` with at least `count` line breaks, unless it is empty.
fn line_break(out: &mut String, count: usize) {
    if out.is_empty() {
        return;
    }
    let have = out.chars().rev().take_while(|&c| c == '\n').count();
    for _ in have..count {
        out.push('\n');
    }
}

/// Appends HTML text: entities decoded, runs of whitespace as one space.
fn push_text(out: &mut String, text: &str) {
    for c in decode_entities(text).chars() {
        if c.is_whitespace() && c != '\u{a0}' {
            if !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
        } else if c == '\u{a0}' {
            out.push(' ');
        } else if !c.is_control() {
            out.push(c);
        }
    }
}

/// The `http(s)` address in an `<a …>` tag's `href`, if it has one.
fn href(tag: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find("href=")? + "href=".len();
    let value = &tag[at..];
    let value = match value.chars().next()? {
        quote @ ('"' | '\'') => value[1..].split(quote).next()?,
        _ => value.split(|c: char| c.is_whitespace() || c == '>').next()?,
    };
    let address = decode_entities(value.trim());
    let scheme = address.get(..8).map(str::to_ascii_lowercase);
    let web = scheme
        .as_deref()
        .is_some_and(|s| s.starts_with("http://") || s == "https://");
    (web && address.len() <= 2048 && !address.chars().any(char::is_whitespace)).then_some(address)
}

/// `text` with the named entities HTML descriptions use, and numeric ones,
/// decoded. Anything else is left as written.
fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let decoded = after
            .find(';')
            .filter(|&semi| semi <= 10)
            .and_then(|semi| entity(&after[..semi]).map(|c| (c, semi)));
        if let Some((c, semi)) = decoded {
            out.push(c);
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// The character an entity's name (between `&` and `;`) stands for.
fn entity(name: &str) -> Option<char> {
    let code = |digits: &str, radix| u32::from_str_radix(digits, radix).ok().and_then(char::from_u32);
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        "ndash" => Some('–'),
        "mdash" => Some('—'),
        "hellip" => Some('…'),
        "rsquo" => Some('’'),
        "lsquo" => Some('‘'),
        "rdquo" => Some('”'),
        "ldquo" => Some('“'),
        "bull" => Some('•'),
        _ => match name.strip_prefix('#') {
            Some(hex) if hex.starts_with(['x', 'X']) => code(&hex[1..], 16),
            Some(decimal) => code(decimal, 10),
            None => None,
        },
    }
    .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
}

/// Lines without stray spaces, at most one blank line in a row, and no
/// blank lines at either end.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_keeps_its_lines() {
        assert_eq!(
            description("Agenda:\r\n1. Budget\n\n\n\n2. Hiring  \n").as_deref(),
            Some("Agenda:\n1. Budget\n\n2. Hiring")
        );
        assert_eq!(description("a < b and c > d").as_deref(), Some("a < b and c > d"));
        assert_eq!(description(" \n\t "), None);
    }

    #[test]
    fn html_becomes_lines() {
        let html = "<p>Hi all,</p><p>Agenda:<br>\n<ul><li>Budget &amp; plan</li><li>Q&amp;A</li></ul></p>\
                    <div>See <a href=\"https://docs.example.com/x?a=1&amp;b=2\">the doc</a> or \
                    <a href=\"https://example.com/y\">https://example.com/y</a>.</div>\
                    <style>p { color: red }</style><b>Bold</b>&nbsp;text &lt;3 &#8212; &#x2713;";
        assert_eq!(
            description(html).as_deref(),
            Some(
                "Hi all,\n\nAgenda:\n• Budget & plan\n• Q&A\n\n\
                 See the doc (https://docs.example.com/x?a=1&b=2) or https://example.com/y.\n\
                 Bold text <3 — ✓"
            )
        );
    }

    #[test]
    fn odd_markup_doesnt_lose_text() {
        assert_eq!(
            description("<b>open tag <never closed").as_deref(),
            Some("open tag <never closed")
        );
        assert_eq!(
            description("<i>x</i> &bogus; &amp").as_deref(),
            Some("x &bogus; &amp")
        );
        // Only web links are kept from an href.
        assert_eq!(
            description("<a href=\"javascript:alert(1)\">click</a>").as_deref(),
            Some("click")
        );
    }

    #[test]
    fn long_text_is_capped_on_a_character() {
        let long = "é".repeat(MAX_DESCRIPTION_CHARS + 50);
        let capped = description(&long).unwrap();
        assert_eq!(capped.chars().count(), MAX_DESCRIPTION_CHARS);
        assert!(capped.ends_with('…'));
        assert_eq!(location(&"x".repeat(2000)).unwrap().chars().count(), 1000);
        assert_eq!(
            location("  Room 4,\n  2nd floor ").as_deref(),
            Some("Room 4, 2nd floor")
        );
        assert_eq!(location("   "), None);
    }

    #[test]
    fn guests_are_people_organiser_first() {
        let guest = |email: &str| Attendee {
            email: Some(email.into()),
            ..Attendee::default()
        };
        let list = [
            Attendee {
                response_status: Some("tentative".into()),
                ..guest("ann@example.com")
            },
            Attendee {
                resource: true,
                ..guest("room-4@resource.example.com")
            },
            Attendee {
                is_self: true,
                response_status: Some("accepted".into()),
                ..guest("me@example.com")
            },
            Attendee {
                organizer: true,
                display_name: Some("Bo".into()),
                response_status: Some("declined".into()),
                ..guest("bo@example.com")
            },
            Attendee::default(),
        ];
        let people = attendees(&list);
        let emails: Vec<&str> = people.iter().filter_map(|a| a.email.as_deref()).collect();
        assert_eq!(emails, ["bo@example.com", "me@example.com", "ann@example.com"]);
        assert_eq!(people[0].name.as_deref(), Some("Bo"));
        assert_eq!(people[0].response, AttendeeResponse::Declined);
        assert!(people[0].is_organizer && people[1].is_self);
        assert_eq!(people[2].response, AttendeeResponse::Tentative);
        assert_eq!(attendees(&vec![guest("x@example.com"); 150]).len(), MAX_ATTENDEES);
    }
}
