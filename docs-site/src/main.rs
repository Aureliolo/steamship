pub mod check;
pub mod commands;
pub mod home;
pub mod markdown;
pub mod package;

use std::env;
use std::fmt::{self, Write as _};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::CommandFactory as _;
use markdown::escaped;
use steamship::cli::Cli;
use steamship::show::SHIP;

const SITE_URL: &str = "https://aureliolo.github.io/steamship";

#[derive(Debug, Clone, Copy)]
enum Source {
    File(&'static str),
    Home,
    Commands,
}

#[derive(Debug, Clone, Copy)]
struct Page {
    source: Source,
    name: &'static str,
    title: &'static str,
    nav: &'static str,
    summary: &'static str,
}

const PAGES: [Page; 8] = [
    Page {
        source: Source::Home,
        name: "index",
        title: "steamship",
        nav: "Overview",
        summary: "Upload your game's builds to Steam from a terminal, CI or an AI app. Scripts and files \
                  are checked before anything is sent. Install it and see how.",
    },
    Page {
        source: Source::File("install.md"),
        name: "install",
        title: "Install",
        nav: "Install",
        summary: "Installing, verifying and upgrading steamship, and the steamcmd it pins.",
    },
    Page {
        source: Source::File("uploading.md"),
        name: "uploading",
        title: "Uploading",
        nav: "Uploading",
        summary: "Logging in, checking scripts, uploading builds and Workshop items, and branches.",
    },
    Page {
        source: Source::File("games.md"),
        name: "games",
        title: "Shipping a game",
        nav: "Games",
        summary: "Commands run in a game's folder, its layout, and its steamship.toml.",
    },
    Page {
        source: Source::File("ci.md"),
        name: "ci",
        title: "Uploading from CI",
        nav: "CI",
        summary: "Uploads from GitHub Actions or any other CI, and keeping steamship current.",
    },
    Page {
        source: Source::File("mcp.md"),
        name: "mcp",
        title: "AI apps",
        nav: "AI apps",
        summary: "Letting an AI app check and upload a game, and what it may do.",
    },
    Page {
        source: Source::File("privacy.md"),
        name: "privacy",
        title: "Privacy",
        nav: "Privacy",
        summary: "What steamship keeps, where and for how long, and who it connects to.",
    },
    Page {
        source: Source::Commands,
        name: "commands",
        title: "Commands",
        nav: "Commands",
        summary: "Every command and option, the exit codes and the environment, from the CLI.",
    },
];

fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    if let [mode, out] = arguments.as_slice()
        && mode == "package"
    {
        return match package::write(Path::new(out)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                let _said: io::Result<()> = writeln!(
                    io::stderr(),
                    "the man pages and completions were not written: {why}"
                );
                ExitCode::FAILURE
            }
        };
    }
    match build(&root.join("docs"), &root.join("target").join("site")) {
        Ok(published) => {
            let said = writeln!(io::stdout(), "built {}", published.display());
            if said.is_ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(why) => {
            let _said: io::Result<()> = writeln!(io::stderr(), "the site was not built: {why}");
            ExitCode::FAILURE
        }
    }
}

fn build(docs: &Path, out: &Path) -> Result<PathBuf, String> {
    refuse_orphans(docs)?;
    let template = read(&docs.join("theme").join("page.html"))?;
    let version = Cli::command().get_version().unwrap_or_default().to_owned();
    if out.exists() {
        fs::remove_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    }
    fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;

    let mut texts = Vec::with_capacity(PAGES.len());
    for page in PAGES {
        let (body, text) = match page.source {
            Source::File(file) => {
                let written = read(&docs.join(file))?.replace("{{version}}", &version);
                (markdown::to_html(&written), written)
            }
            Source::Home => (home::html(&version), home::text(&version)),
            Source::Commands => (commands::html(), commands::text()),
        };
        write(
            &out.join(format!("{}.html", page.name)),
            &fill(&template, page, &body, &version),
        )?;
        write(&out.join(format!("{}.md", page.name)), &text)?;
        texts.push(text);
    }
    for asset in ["site.css", "ship.svg"] {
        let _bytes: u64 = fs::copy(docs.join("theme").join(asset), out.join(asset))
            .map_err(|error| format!("{asset}: {error}"))?;
    }
    write(&out.join("llms.txt"), &llms())?;
    write(&out.join("llms-full.txt"), &texts.join("\n---\n\n"))?;
    // Pages would otherwise run the site through Jekyll, which drops some files.
    write(&out.join(".nojekyll"), "")?;
    check::site(out)?;
    Ok(out.to_path_buf())
}

fn fill(template: &str, page: Page, body: &str, version: &str) -> String {
    let title = if matches!(page.source, Source::Home) {
        page.title.to_owned()
    } else {
        format!("{} \u{b7} steamship", page.title)
    };
    let mut links = String::new();
    for other in PAGES {
        let current = if other.name == page.name {
            r#" class="on" aria-current="page""#
        } else {
            ""
        };
        let _written: fmt::Result = write!(
            links,
            r#"<a href="{}.html"{current}>{}</a>"#,
            other.name, other.nav
        );
    }
    let class = if matches!(page.source, Source::Home) {
        r#" class="home""#
    } else {
        ""
    };
    template
        .replace("{{title}}", &escaped(&title))
        .replace("{{description}}", &escaped(page.summary))
        .replace("{{canonical}}", &format!("{SITE_URL}/{}.html", page.name))
        .replace("{{bodyclass}}", class)
        .replace("{{toplinks}}", &links)
        .replace("{{ship}}", &SHIP.map(escaped).join("\n"))
        .replace("{{version}}", version)
        .replace("{{content}}", body)
}

fn llms() -> String {
    let mut index = String::from(
        "# steamship\n\n> Uploads your game's builds to Steam from a terminal, CI or an AI app (MCP). It \
         checks scripts and files before anything is sent, runs Valve's own steamcmd, and gives the \
         BuildID or the reason it failed.\n\n## Pages\n\n",
    );
    for page in PAGES {
        let _written: fmt::Result = writeln!(
            index,
            "- [{}]({SITE_URL}/{}.md): {}",
            page.title, page.name, page.summary
        );
    }
    index
}

fn refuse_orphans(docs: &Path) -> Result<(), String> {
    let entries = fs::read_dir(docs).map_err(|error| format!("{}: {error}", docs.display()))?;
    for entry in entries {
        let name = entry
            .map_err(|error| format!("{}: {error}", docs.display()))?
            .file_name();
        let name = name.to_string_lossy();
        let published = PAGES
            .iter()
            .any(|page| matches!(page.source, Source::File(file) if file == name));
        if name.ends_with(".md") && name != "README.md" && !published {
            return Err(format!(
                "docs/{name} is published by no page. Add it to PAGES in docs-site/src/main.rs"
            ));
        }
    }
    Ok(())
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn write(path: &Path, contents: &str) -> Result<(), String> {
    fs::write(path, contents).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::process;

    use super::*;

    #[test]
    fn a_page_is_filled_into_the_template_with_its_own_link_marked() {
        let template = "{{title}}|{{description}}|{{canonical}}|{{bodyclass}}|{{toplinks}}|{{ship}}|{{version}}|{{content}}";
        let install = PAGES.get(1).copied().unwrap_or(PAGES[0]);
        let filled = fill(template, install, "<p>body</p>", "1.2.3");
        assert!(filled.starts_with("Install \u{b7} steamship|"), "{filled}");
        assert!(
            filled.contains(&format!("{SITE_URL}/install.html")),
            "{filled}"
        );
        assert!(
            filled.contains(r#"<a href="install.html" class="on" aria-current="page">Install</a>"#),
            "{filled}"
        );
        assert!(
            filled.contains(r#"<a href="index.html">Overview</a>"#),
            "{filled}"
        );
        assert!(
            filled.ends_with(&format!(
                "|{}|1.2.3|<p>body</p>",
                SHIP.map(escaped).join("\n")
            )),
            "the ship the terminal draws, then the version: {filled}"
        );
        let home = fill(template, PAGES[0], "", "1.2.3");
        assert!(home.starts_with("steamship|"), "{home}");
        assert!(home.contains(r#"| class="home"|"#), "{home}");
    }

    #[test]
    fn llms_txt_lists_every_page_by_its_markdown_copy() {
        let index = llms();
        for page in PAGES {
            assert!(
                index.contains(&format!("({SITE_URL}/{}.md): {}", page.name, page.summary)),
                "{index}"
            );
        }
    }

    #[test]
    fn a_page_in_docs_that_nothing_publishes_is_refused() {
        let docs = env::temp_dir().join(format!("steamship-docs-{}", process::id()));
        fs::create_dir_all(&docs).unwrap_or_default();
        for name in ["install.md", "README.md", "notes.txt"] {
            fs::write(docs.join(name), "").unwrap_or_default();
        }
        assert_eq!(refuse_orphans(&docs), Ok(()));
        fs::write(docs.join("forgotten.md"), "").unwrap_or_default();
        let refused = refuse_orphans(&docs);
        fs::remove_dir_all(&docs).unwrap_or_default();
        assert!(
            matches!(&refused, Err(why) if why.starts_with("docs/forgotten.md is published by no page")),
            "{refused:?}"
        );
    }
}
