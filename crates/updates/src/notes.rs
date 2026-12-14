//! Release notes as the update and what's-new cards show them: sections (New, Fixed…), each a
//! list of changes with a title and what it does, read from the changelog's Markdown.

/// What a section of the changelog is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    New,
    Changed,
    Fixed,
    Security,
    /// Another heading, as written.
    Other(String),
}

impl Kind {
    fn of(heading: &str) -> Self {
        match heading.trim().to_lowercase().as_str() {
            "added" | "new" => Self::New,
            "changed" => Self::Changed,
            "fixed" => Self::Fixed,
            "security" => Self::Security,
            _ => Self::Other(heading.trim().to_owned()),
        }
    }

    /// Its label: `NEW`, `FIXED`…
    pub fn label(&self) -> String {
        match self {
            Self::New => "NEW".to_owned(),
            Self::Changed => "CHANGED".to_owned(),
            Self::Fixed => "FIXED".to_owned(),
            Self::Security => "SECURITY".to_owned(),
            Self::Other(heading) => heading.to_uppercase(),
        }
    }
}

/// One section of one version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub kind: Kind,
    /// The version it is of, when the notes span several.
    pub version: Option<String>,
    pub entries: Vec<Entry>,
}

impl Section {
    /// `NEW`, or `NEW IN 0.8.3` with a version.
    pub fn label(&self) -> String {
        match &self.version {
            Some(version) => format!("{} IN {version}", self.kind.label()),
            None => self.kind.label(),
        }
    }
}

/// One change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Its bold start, without the full stop: "A better search in Settings".
    pub title: Option<String>,
    /// What it does (Markdown): the rest of the item.
    pub text: String,
}

/// The sections of a version's notes (`### Added`, then `- **Title.** Text` items). Items
/// before any heading go into a section of their own.
pub fn parse(markdown: &str, version: Option<&str>) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    let mut item: Option<Vec<String>> = None;
    let finish = |item: &mut Option<Vec<String>>, sections: &mut Vec<Section>| {
        if let Some(lines) = item.take() {
            let text = lines.join("\n");
            if sections.is_empty() {
                sections.push(Section {
                    kind: Kind::Other(String::new()),
                    version: version.map(str::to_owned),
                    entries: Vec::new(),
                });
            }
            if let Some(section) = sections.last_mut() {
                section.entries.push(entry(&text));
            }
        }
    };
    for line in markdown.lines() {
        if let Some(heading) = line.strip_prefix("### ") {
            finish(&mut item, &mut sections);
            sections.push(Section {
                kind: Kind::of(heading),
                version: version.map(str::to_owned),
                entries: Vec::new(),
            });
        } else if let Some(start) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            finish(&mut item, &mut sections);
            item = Some(vec![start.to_owned()]);
        } else if let Some(lines) = item.as_mut() {
            if line.trim().is_empty() {
                finish(&mut item, &mut sections);
            } else {
                // A wrapped line, or an item inside the item.
                let line = line.strip_prefix("  ").unwrap_or(line);
                lines.push(line.to_owned());
            }
        }
    }
    finish(&mut item, &mut sections);
    sections.retain(|section| !section.entries.is_empty());
    sections
}

/// The changes in a GitHub release's notes: its "What's new" part, without the install
/// instructions above it.
pub fn of_release(body: &str) -> Vec<Section> {
    let body = body.replace("\r\n", "\n");
    let changes = body.find("\n## What's new").map_or(body.as_str(), |at| {
        let rest = &body[at + 1..];
        rest.split_once('\n').map_or("", |(_, rest)| rest)
    });
    parse(changes, None)
}

fn entry(text: &str) -> Entry {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("**")
        && let Some((title, after)) = rest.split_once("**")
    {
        let title = title.trim().trim_end_matches(['.', ':']).trim();
        if !title.is_empty() {
            return Entry {
                title: Some(title.to_owned()),
                text: after.trim().to_owned(),
            };
        }
    }
    Entry {
        title: None,
        text: text.to_owned(),
    }
}

/// `2026-12-14` as `14 December 2026`; anything else as it is.
pub fn long_date(date: &str) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let mut parts = date.get(..10).unwrap_or(date).split('-');
    let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else {
        return date.to_owned();
    };
    let (Ok(month), Ok(day)) = (month.parse::<usize>(), day.parse::<u32>()) else {
        return date.to_owned();
    };
    match MONTHS.get(month.wrapping_sub(1)) {
        Some(name) => format!("{day} {name} {year}"),
        None => date.to_owned(),
    }
}

#[cfg(test)]
mod tests {

    use super::{Entry, Kind, Section, long_date, of_release, parse};

    #[test]
    fn reads_sections_and_their_changes() {
        let notes = "### Added\n\n- **A better search.** It lists every result\n  from all pages.\n\
                     - **Docs search:** results while you type.\n\n### Fixed\n\n\
                     - Install notes no longer say npm.\n";
        assert_eq!(
            parse(notes, Some("0.8.3")),
            [
                Section {
                    kind: Kind::New,
                    version: Some("0.8.3".into()),
                    entries: vec![
                        Entry {
                            title: Some("A better search".into()),
                            text: "It lists every result\nfrom all pages.".into(),
                        },
                        Entry {
                            title: Some("Docs search".into()),
                            text: "results while you type.".into(),
                        },
                    ],
                },
                Section {
                    kind: Kind::Fixed,
                    version: Some("0.8.3".into()),
                    entries: vec![Entry {
                        title: None,
                        text: "Install notes no longer say npm.".into(),
                    }],
                },
            ]
        );
        assert_eq!(parse(notes, Some("0.8.3"))[0].label(), "NEW IN 0.8.3");
    }

    #[test]
    fn a_release_without_its_install_notes() {
        let body = "## Install\r\n\r\n- **macOS** with Homebrew\r\n\r\n## What's new in 0.8.4\r\n\
                    ### Fixed\r\n\r\n- **Errors.** Readable.\r\n";
        let sections = of_release(body);
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].label(), "FIXED");
        assert_eq!(sections[0].entries[0].title.as_deref(), Some("Errors"));
    }

    #[test]
    fn dates_in_words() {
        assert_eq!(long_date("2026-12-14"), "14 December 2026");
        assert_eq!(long_date("2026-12-14T10:00:00Z"), "14 December 2026");
        assert_eq!(long_date("soon"), "soon");
    }
}
