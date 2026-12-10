//! The rules of the in-app path entry, and which failure of a file dialog falls back to it.

use std::sync::mpsc::{channel, Receiver};

use super::*;
use crate::events::{AppEvent, Bus, FilePurpose};
use crate::files::{finish, Outcome};

fn bus() -> (Bus, Receiver<AppEvent>) {
    let (tx, rx) = channel();
    (Bus::new(tx, egui::Context::default()), rx)
}

fn reply(paths: Vec<PathBuf>) -> AppEvent {
    AppEvent::File { purpose: FilePurpose::TftpFolder, path: paths.into_iter().next() }
}

fn run(outcome: Outcome) -> AppEvent {
    let (bus, rx) = bus();
    finish(&bus, Pick::Folder, "Pick".into(), None, reply, outcome);
    rx.try_recv().expect("an event")
}

#[test]
fn no_portal_or_a_failed_portal_asks_in_the_app_but_a_cancel_does_not() {
    match run(Outcome::NoPortal("no bus".into())) {
        AppEvent::FileAsk(ask) => {
            assert_eq!(ask.kind, Pick::Folder);
            assert_eq!(ask.title, "Pick");
            // The in-app answer goes through the same reply.
            match (ask.reply)(vec![PathBuf::from("/x")]) {
                AppEvent::File { purpose: FilePurpose::TftpFolder, path } => {
                    assert_eq!(path, Some(PathBuf::from("/x")))
                }
                _ => panic!("the reply closure is kept"),
            }
        }
        _ => panic!("no portal must ask in the app"),
    }
    assert!(matches!(run(Outcome::NoPortal("no bus".into())), AppEvent::FileAsk(a) if a.note.is_none()));
    // The user cancelled: an answer of no paths, no question.
    assert!(matches!(run(Outcome::Paths(Vec::new())), AppEvent::File { path: None, .. }));
    assert!(matches!(run(Outcome::Paths(vec![PathBuf::from("a")])), AppEvent::File { path: Some(_), .. }));
    // The portal failed (e.g. AccessDenied, not a cancel): the same in-app question, the error as its note.
    match run(Outcome::Failed("desktop portal request failed: AccessDenied".into())) {
        AppEvent::FileAsk(ask) => {
            assert_eq!(ask.note.as_deref(), Some("desktop portal request failed: AccessDenied"));
            assert!(matches!((ask.reply)(Vec::new()), AppEvent::File { path: None, .. }), "same reply");
        }
        _ => panic!("a failed portal must ask in the app"),
    }
}

#[test]
fn the_typed_path_is_checked_for_what_the_dialog_wants() {
    let dir = std::env::temp_dir().join(format!("tw-path-ask-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.bin");
    std::fs::write(&file, b"x").unwrap();
    let one = Pick::Open { multiple: false };
    let many = Pick::Open { multiple: true };
    let s = |p: &Path| p.display().to_string();
    assert_eq!(parse(one, "  "), Err("files.ask_empty"));
    assert_eq!(parse(one, &s(&file)), Ok(vec![file.clone()]));
    assert_eq!(parse(one, &format!("\"{}\"", s(&file))), Ok(vec![file.clone()]));
    assert_eq!(parse(one, &s(&dir)), Err("files.ask_not_file"));
    assert_eq!(parse(many, &format!("{}\n\n{}\n", s(&file), s(&file))), Ok(vec![file.clone(), file.clone()]));
    assert_eq!(parse(many, &format!("{}\n{}", s(&file), s(&dir.join("none")))), Err("files.ask_not_file"));
    assert_eq!(parse(Pick::Folder, &s(&dir)), Ok(vec![dir.clone()]));
    assert_eq!(parse(Pick::Folder, &s(&file)), Err("files.ask_not_folder"));
    assert_eq!(parse(Pick::Save, &s(&dir.join("new.txt"))), Ok(vec![dir.join("new.txt")]));
    assert_eq!(parse(Pick::Save, &s(&dir)), Err("files.ask_is_folder"));
    assert_eq!(parse(Pick::Save, &s(&dir.join("no").join("x.txt"))), Err("files.ask_no_folder"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every open, save and folder dialog of the app goes through `files::pick_*` (and so through `finish`
/// and its in-app fallback): no other file opens a system dialog itself.
#[test]
fn only_files_rs_opens_a_system_dialog() {
    fn walk(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = Vec::new();
    walk(&src, &mut all);
    assert!(all.len() > 50, "{}", all.len());
    for p in all {
        let rel = p.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        if rel == "files.rs" || rel == "files/portal.rs" || rel.ends_with("_tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        for needle in ["rfd::", "portal::pick", "FileChooser"] {
            assert!(!text.contains(needle), "{rel} uses {needle}: dialogs belong in files.rs");
        }
    }
}
