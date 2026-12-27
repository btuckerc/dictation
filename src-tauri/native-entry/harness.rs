#[path = "../src/native_entry.rs"]
mod native_entry;
use native_entry::{begin, enabled, take};
use std::{env, fs, time::Instant};

fn main() {
    assert!(enabled());
    if env::args().len() > 1 {
        begin();
        assert!(take().is_none());
        return;
    }
    let source = env::var_os("DICTATION_IMK_EXECUTABLE").unwrap();
    env::set_var("DICTATION_IMK_EXECUTABLE", "/wrong");
    begin();
    assert!(take().is_none());
    env::set_var("DICTATION_IMK_EXECUTABLE", source);
    for case in [
        "secure",
        "marked",
        "empty_mark",
        "late_mark",
        "legacy",
        "focus",
        "selection",
        "held",
        "stall",
        "cancel",
        "late_cancel",
        "late_focus",
        "ambiguous",
        "release",
        "tab",
        "cr",
        "nul",
        "limit",
        "unicode",
        "long",
    ] {
        fs::write("scenario", case).unwrap();
        let _ = fs::remove_file("edit");
        begin();
        let ticket = take();
        assert!(take().is_none());
        if matches!(case, "secure" | "marked" | "empty_mark" | "legacy") {
            assert!(ticket.is_none(), "{case}");
            continue;
        }
        let ticket = ticket.expect(case);
        if case == "cancel" {
            drop(ticket);
            continue;
        }
        let text = match case {
            "tab" => "\t".into(),
            "cr" => "\r".into(),
            "nul" => "\0".into(),
            "limit" => "x".repeat(65537),
            "long" => "🐑".repeat(16384),
            _ => "A\u{301} 中文 👩‍💻\nline two".into(),
        };
        let result = ticket.commit(&text, || case == "late_cancel");
        let success = matches!(case, "unicode" | "long" | "release");
        assert_eq!(result.is_ok(), success, "{case} {result:?}");
        let edit = fs::read_to_string("edit").ok();
        assert_eq!(
            edit,
            (success || case == "ambiguous").then(|| format!("a{text}z")),
            "{case}"
        );
    }
    println!("20 scenarios and wrong server passed");
    fs::write("scenario", "bench").unwrap();
    let text = "abc🐑é".repeat(28);
    let mut setup = vec![];
    let mut commit = vec![];
    for _ in 0..501 {
        let start = Instant::now();
        begin();
        let ticket = take().unwrap();
        setup.push(start.elapsed());
        let start = Instant::now();
        ticket.commit(&text, || false).unwrap();
        commit.push(start.elapsed());
    }
    setup.sort();
    commit.sort();
    println!(
        "501 x {} bytes, setup median {:?} p95 {:?}, commit median {:?} p95 {:?}",
        text.len(),
        setup[250],
        setup[475],
        commit[250],
        commit[475]
    );
}
