//! Pending updates of Nutch, winget, scoop and Windows Update: reading what their
//! commands print, what is left out, and what "Update all" runs.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// Nutch itself, from its GitHub releases.
    Nutch,
    Winget,
    Scoop,
    Windows,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Nutch => "Nutch",
            Source::Winget => "winget",
            Source::Scoop => "scoop",
            Source::Windows => "Windows Update",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    /// What the source's own command takes; empty for Windows updates.
    pub id: String,
    pub name: String,
    /// The version on offer, where the source says it.
    #[serde(default)]
    pub version: String,
}

/// winget's exit codes that say it cannot upgrade this package here: not
/// applicable, another install technology, no applicable installer, system not
/// supported, upgrade not supported.
const REFUSALS: [i32; 5] = [
    0x8A15_002Bu32 as i32,
    0x8A15_008Eu32 as i32,
    0x8A15_0010u32 as i32,
    0x8A15_0113u32 as i32,
    0x8A15_0114u32 as i32,
];

/// The line that notes an offer winget refused.
fn offer(package: &Package) -> String {
    format!("{}|{}", package.id, package.version)
}

/// Without the offers noted in `refused`, one per line. A newer version of the
/// same package is a new offer.
pub fn without_refused(packages: Vec<Package>, refused: &str) -> Vec<Package> {
    let refused: Vec<&str> = refused
        .lines()
        .map(|line| line.trim_start_matches('\u{feff}').trim())
        .collect();
    packages
        .into_iter()
        .filter(|package| !refused.contains(&offer(package).as_str()))
        .collect()
}

/// Without the color codes and the lines a spinner overwrote.
fn plain(output: &str) -> Vec<String> {
    output
        .lines()
        .map(|line| {
            let line = line.trim_end_matches('\r');
            let line = line.rsplit('\r').next().unwrap_or_default();
            let mut clean = String::with_capacity(line.len());
            let mut chars = line.chars();
            while let Some(c) = chars.next() {
                if c == '\u{1b}' {
                    // Up to the letter that ends the sequence.
                    chars.by_ref().find(char::is_ascii_alphabetic);
                } else {
                    clean.push(c);
                }
            }
            clean
        })
        .collect()
}

fn is_rule(line: &str) -> bool {
    line.starts_with("--") && line.chars().all(|c| c == '-' || c == ' ')
}

/// The text of the column from `start` up to `end`, by characters.
fn column(line: &[char], start: usize, end: Option<usize>) -> String {
    let end = end.unwrap_or(line.len()).min(line.len());
    let start = start.min(end);
    line[start..end]
        .iter()
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Where each word of a line starts, in characters.
fn word_starts(line: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut inside = false;
    for (index, c) in line.chars().enumerate() {
        if c != ' ' && !inside {
            starts.push(index);
        }
        inside = c != ' ';
    }
    starts
}

/// The packages of `winget upgrade`. Its headings follow the display language,
/// so only their places are used: name, id, version, available, source.
pub fn parse_winget(output: &str) -> Vec<Package> {
    let lines = plain(output);
    let mut found: Vec<Package> = Vec::new();
    // There may be a second table, for packages that must be asked for.
    for (rule, _) in lines.iter().enumerate().filter(|(_, l)| is_rule(l)) {
        let Some(heading) = rule.checked_sub(1).map(|index| &lines[index]) else {
            continue;
        };
        let starts = word_starts(heading);
        if starts.len() < 4 {
            continue;
        }
        for line in &lines[rule + 1..] {
            let chars: Vec<char> = line.chars().collect();
            // A row has a version on offer, and its columns do not run into
            // each other; the summary under the table fails both.
            let apart = |at: usize| at <= chars.len() && chars.get(at - 1) == Some(&' ');
            if chars.len() <= starts[3] || !apart(starts[1]) || !apart(starts[2]) {
                break;
            }
            let id = column(&chars, starts[1], Some(starts[2]));
            if id.is_empty() || id.contains(' ') {
                break;
            }
            let name = column(&chars, starts[0], Some(starts[1]));
            let version = column(&chars, starts[3], starts.get(4).copied());
            if !found.iter().any(|package| package.id == id) {
                found.push(Package { id, name, version });
            }
        }
    }
    found
}

/// The apps of `scoop status` that have a newer version and are not held.
pub fn parse_scoop(output: &str) -> Vec<Package> {
    let lines = plain(output);
    let Some(rule) = lines.iter().position(|line| is_rule(line)) else {
        return Vec::new();
    };
    // The rule has dashes under each column.
    let starts = word_starts(&lines[rule]);
    if starts.len() < 3 {
        return Vec::new();
    }
    lines[rule + 1..]
        .iter()
        .take_while(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let chars: Vec<char> = line.chars().collect();
            let name = column(&chars, starts[0], Some(starts[1]));
            let latest = column(&chars, starts[2], starts.get(3).copied());
            let info = starts
                .get(4)
                .map(|&start| column(&chars, start, None))
                .unwrap_or_default();
            let wanted =
                !name.is_empty() && !latest.is_empty() && !info.to_lowercase().contains("held");
            wanted.then(|| Package {
                id: name.clone(),
                name,
                version: latest,
            })
        })
        .collect()
}

/// Without what the config skips. winget and scoop skip by id or name; Windows
/// updates by any part of their title.
pub fn without(source: Source, packages: Vec<Package>, exclude: &[String]) -> Vec<Package> {
    let skipped = |package: &Package| {
        exclude.iter().filter(|e| !e.is_empty()).any(|entry| {
            let entry = entry.to_lowercase();
            if source == Source::Windows {
                package.name.to_lowercase().contains(&entry)
            } else {
                package.id.to_lowercase() == entry || package.name.to_lowercase() == entry
            }
        })
    };
    packages.into_iter().filter(|p| !skipped(p)).collect()
}

/// An id that can stand in a command line as it is.
fn safe(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
}

/// The event "Update all" sets when it is through, so that the source is
/// asked again at once.
pub fn done_event(source: Source) -> String {
    format!(r"Local\nutch-updated-{}", source.name().replace(' ', "_"))
}

/// The PowerShell lines "Update all" runs; `None` where there is no command.
/// With `refused`, a file, each winget upgrade that is refused is noted there.
pub fn script(source: Source, packages: &[Package], refused: Option<&str>) -> Option<String> {
    let safe = packages.iter().filter(|package| safe(&package.id));
    let codes = REFUSALS.map(|code| code.to_string()).join(",");
    let lines: Vec<String> = match source {
        Source::Winget => safe
            .flat_map(|package| {
                let id = &package.id;
                let upgrade = format!("winget upgrade --id '{id}' --exact --include-unknown");
                // The version goes into a quoted string.
                let note = refused
                    .filter(|_| !package.version.is_empty())
                    .filter(|_| !package.version.contains(['\'', '\u{2018}', '\u{2019}']))
                    .map(|file| {
                        let file = file.replace('\'', "''");
                        format!(
                            "if ($LASTEXITCODE -in {codes}) {{ Add-Content -LiteralPath '{file}' \
                             -Value '{}' }}",
                            offer(package)
                        )
                    });
                std::iter::once(upgrade).chain(note)
            })
            .collect(),
        Source::Scoop => safe
            .map(|package| format!("scoop update '{}'", package.id))
            .collect(),
        Source::Nutch | Source::Windows => Vec::new(),
    };
    (!lines.is_empty()).then(|| {
        let event = done_event(source);
        // Without Nutch listening there is nothing to tell.
        format!(
            "{}\ntry {{ $null = [Threading.EventWaitHandle]::OpenExisting('{event}').Set() }} catch {{}}",
            lines.join("\n")
        )
    })
}

/// `winget 11 · scoop 1`, of the sources that have any.
pub fn summary<'a>(counts: impl IntoIterator<Item = (&'a Source, usize)>) -> String {
    counts
        .into_iter()
        .filter(|&(_, count)| count > 0)
        .map(|(source, count)| format!("{} {count}", source.name()))
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINGET: &str = "\
   -\r   \\\r\
Name                 Id                       Version         Available       Source
-------------------------------------------------------------------------------------
GitHub CLI           GitHub.cli               2.104.0         2.106.0         winget
Ubisoft Connect      Ubisoft.Connect          < 175.2.0.13423 175.2.0.13423   winget
Warframe             DigitalExtremes.Warframe Unknown         1.0.0           winget
11 upgrades available.

The following packages have an upgrade available, but require explicit targeting for upgrade:
Name    Id           Version Available Source
---------------------------------------------
Discord Discord.Discord 1.0  1.1       winget
";

    fn ids(packages: &[Package]) -> Vec<&str> {
        packages.iter().map(|p| p.id.as_str()).collect()
    }

    #[test]
    fn reads_the_winget_table() {
        let found = parse_winget(WINGET);
        assert_eq!(
            ids(&found[..3]),
            ["GitHub.cli", "Ubisoft.Connect", "DigitalExtremes.Warframe"]
        );
        assert_eq!(found[0].name, "GitHub CLI");
        assert_eq!(found[0].version, "2.106.0");
        assert!(parse_winget("No installed package found.").is_empty());
    }

    #[test]
    fn reads_the_scoop_table() {
        let output = "\
\u{1b}[33mWARN  Scoop bucket(s) out of date.\u{1b}[0m

Name Installed Version Latest Version Missing Dependencies Info
---- ----------------- -------------- -------------------- ----
pnpm 12.23.0           12.24.0
git  2.1               2.2                                 Held package
vim  9.0                              gawk

";
        assert_eq!(ids(&parse_scoop(output)), ["pnpm"]);
        assert!(parse_scoop("Everything is ok!").is_empty());
    }

    fn package(id: &str) -> Package {
        Package {
            id: id.into(),
            name: format!("The {id}"),
            version: "2.0".into(),
        }
    }

    #[test]
    fn a_refused_offer_stays_away_until_a_newer_one() {
        let list = vec![package("a.b"), package("c.d")];
        let left = without_refused(list.clone(), "\u{feff}a.b|2.0\r\nc.d|1.0\r\n");
        assert_eq!(ids(&left), ["c.d"]);
        let lines = script(Source::Winget, &list[..1], Some(r"C:\o'x\no.txt")).unwrap();
        assert!(lines.contains("-1978335189,-1978335090"));
        assert!(lines.contains(r"-LiteralPath 'C:\o''x\no.txt' -Value 'a.b|2.0'"));
    }

    #[test]
    fn leaves_out_what_is_excluded() {
        let list = vec![package("Microsoft.Edge"), package("GitHub.cli")];
        let skip = ["microsoft.edge".to_owned()];
        assert_eq!(
            ids(&without(Source::Winget, list.clone(), &skip)),
            ["GitHub.cli"]
        );
        let part = ["github".to_owned()];
        assert_eq!(without(Source::Winget, list.clone(), &part).len(), 2);
        assert_eq!(without(Source::Windows, list, &part).len(), 1);
    }

    #[test]
    fn writes_only_safe_commands() {
        let list = [package("a.b"), package("x'; calc")];
        // The one command, then the word that it is done.
        let lines = script(Source::Winget, &list, None).unwrap();
        let (command, done) = lines.split_once('\n').unwrap();
        assert_eq!(
            command,
            "winget upgrade --id 'a.b' --exact --include-unknown"
        );
        assert!(done.contains(r"OpenExisting('Local\nutch-updated-winget').Set()"));
        assert!(!done.contains('\n'));
        assert_eq!(script(Source::Windows, &list, None), None);
        assert_eq!(
            summary([(&Source::Winget, 11), (&Source::Scoop, 0)]),
            "winget 11"
        );
    }
}
