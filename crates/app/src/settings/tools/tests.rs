use std::path::Path;

use pi_config::tools::Tool;
use pi_sessions::Mode;

use super::catalog::{
    Listing, Offer, Switches, guideline_lines, kept_listing, kept_path, list, offer, order, origin,
    summary, thousands, tokens,
};

fn tool(name: &str, extension: Option<&str>, active: bool) -> Tool {
    Tool {
        name: name.into(),
        description: String::new(),
        guidelines: Vec::new(),
        schema: String::new(),
        parameters: Vec::new(),
        extension: extension.map(Into::into),
        active,
    }
}

#[test]
fn origins_are_named_plainly() {
    let app = Path::new("/home/me/.pi/agent/pistachio");
    let name = |extension| origin(&tool("t", extension, true), Some(app));
    assert_eq!(name(None), "pi");
    assert_eq!(
        name(Some("/home/me/.pi/agent/pistachio/python/extension.ts")),
        "Pistachio"
    );
    assert_eq!(name(Some("/home/me/.pi/agent/extensions/todo.ts")), "todo");
    assert_eq!(
        name(Some("/home/me/.pi/agent/extensions/mcp/index.ts")),
        "mcp"
    );
}

#[test]
fn how_tools_are_offered() {
    let none: &[String] = &[];
    let on: &[String] = &["grep".to_owned()];
    assert_eq!(
        offer(
            Mode::Chat,
            &tool("web_search", None, false),
            &switches(true, none)
        ),
        Some(Offer::WithWebSearch)
    );
    assert_eq!(
        offer(
            Mode::Chat,
            &tool("python", None, true),
            &switches(false, none)
        ),
        Some(Offer::Switch(false))
    );
    assert_eq!(
        offer(
            Mode::Chat,
            &tool("python", None, false),
            &switches(true, none)
        ),
        Some(Offer::Switch(true))
    );
    // Chats never offer pi's file tools, though pi lists them.
    assert_eq!(
        offer(
            Mode::Chat,
            &tool("read", None, false),
            &switches(true, none)
        ),
        None
    );
    // The optional Code tools follow their switches, whatever pi reported.
    assert_eq!(
        offer(Mode::Code, &tool("grep", None, false), &switches(true, on)),
        Some(Offer::Switch(true))
    );
    assert_eq!(
        offer(
            Mode::Code,
            &tool("codemode", None, true),
            &switches(true, on)
        ),
        Some(Offer::Switch(false))
    );
    assert_eq!(
        offer(Mode::Code, &tool("read", None, true), &switches(true, none)),
        Some(Offer::Always)
    );
    assert_eq!(
        offer(
            Mode::Code,
            &tool("powershell", None, false),
            &switches(true, none)
        ),
        None
    );
    assert!(Offer::Switch(true).counted() && !Offer::Switch(false).counted());
    assert!(Offer::Always.counted() && !Offer::WithWebSearch.counted());
}

fn switches(python: bool, code_tools: &[String]) -> Switches<'_> {
    Switches {
        python,
        code_tools,
        help: true,
        sandbox: true,
        images: false,
    }
}

/// `request_user_help` has a switch, and goes with every message only while the sandbox is
/// on too (pi reports it inactive when the sandbox is off).
#[test]
fn the_help_tool_needs_its_switch_and_the_sandbox() {
    let help = tool(sandbox::help::TOOL, Some("/x/sandbox/extension.ts"), false);
    let offered = |help_on, sandbox| {
        offer(
            Mode::Code,
            &help,
            &Switches {
                python: true,
                code_tools: &[],
                help: help_on,
                sandbox,
                images: false,
            },
        )
        .expect("offered in Code sessions")
    };
    let on = offered(true, true);
    assert!(on.counted() && on.switch() == Some(true));
    let no_sandbox = offered(true, false);
    assert!(!no_sandbox.counted() && no_sandbox.sometimes() && !no_sandbox.off());
    let off = offered(false, true);
    assert!(!off.counted() && off.off() && !off.sometimes());
    assert_eq!(offer(Mode::Chat, &help, &switches(true, &[])), None);
}

/// `monitor` sits right below `request_user_help`, even switched off.
#[test]
fn monitor_follows_the_help_tool() {
    let mut read = tool("read", None, true);
    read.description = "A long description, larger than the others.".into();
    let help = tool(sandbox::help::TOOL, Some("/x/sandbox/extension.ts"), false);
    let monitor = tool(
        sandbox::monitor::TOOL,
        Some("/x/sandbox/extension.ts"),
        false,
    );
    let mut rows = [
        (&read, Offer::Always),
        (&monitor, Offer::Switch(false)),
        (
            &help,
            Offer::WithSandbox {
                on: true,
                sandbox: true,
            },
        ),
    ];
    rows.sort_by_key(|(tool, offer)| order(tool, *offer));
    let names: Vec<&str> = rows.iter().map(|(tool, _)| tool.name.as_str()).collect();
    assert_eq!(names, [sandbox::help::TOOL, sandbox::monitor::TOOL, "read"]);
}

#[test]
fn edited_guidelines_are_one_per_line() {
    assert_eq!(
        guideline_lines("  Use it.\n\n- Not this way \n"),
        ["Use it.", "- Not this way"]
    );
    assert_eq!(guideline_lines("\n \n"), Vec::<String>::new());
}

#[test]
fn summaries_are_ours_or_the_first_sentence() {
    assert_eq!(
        summary(&tool("edit", None, true)),
        "Changes part of a file by replacing exact text."
    );
    let mut other = tool("todo", Some("/x/todo.ts"), true);
    other.description = "Keeps a list. Use it to plan.\nMore.".into();
    assert_eq!(summary(&other), "Keeps a list.");
}

#[test]
fn sizes_read_easily() {
    assert_eq!(tokens(10), "3");
    assert_eq!(tokens(4_800), "1.2k");
    assert_eq!(thousands(4_960), "4,960");
    assert_eq!(thousands(1_234_567), "1,234,567");
    assert_eq!(thousands(12), "12");
}

#[test]
fn names_are_listed_in_words() {
    assert_eq!(list(&["grep"]), "grep");
    assert_eq!(list(&["grep", "find", "ls"]), "grep, find and ls");
}

/// pi's last report shows at once; one that is missing or can't be read means asking pi.
#[test]
fn the_last_report_is_shown_until_pi_answers() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        kept_listing(dir.path(), Mode::Chat),
        Listing::Asking
    ));
    std::fs::write(
        kept_path(dir.path(), Mode::Chat),
        r#"[{"name":"web_search","path":"builtin:web_search","active":true}]"#,
    )
    .unwrap();
    match kept_listing(dir.path(), Mode::Chat) {
        Listing::Listed(tools) => assert_eq!(tools[0].name, "web_search"),
        other => panic!("expected the kept tools, got {other:?}"),
    }
    assert!(matches!(
        kept_listing(dir.path(), Mode::Code),
        Listing::Asking
    ));
    std::fs::write(kept_path(dir.path(), Mode::Code), "not json").unwrap();
    assert!(matches!(
        kept_listing(dir.path(), Mode::Code),
        Listing::Asking
    ));
}
