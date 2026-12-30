use crate::weread;
use std::path::Path;

pub fn weread_cli(args: &[String]) -> i32 {
    let action = args.get(1).map(String::as_str).unwrap_or("");
    let mut settings = "/mnt/us/kindle-rust/config/weread.lua".to_string();
    let mut dry_run = false;
    let mut positional: Vec<&str> = Vec::new();
    let mut i = 2usize;
    while i < args.len() {
        match args[i].as_str() {
            "--settings" => {
                i += 1;
                match args.get(i) {
                    Some(v) => settings = v.clone(),
                    None => {
                        eprintln!("usage: --weread-progress BOOK_ID [--settings weread.lua] [--dry-run]");
                        return 2;
                    }
                }
            }
            "--dry-run" => dry_run = true,
            other => positional.push(other),
        }
        i += 1;
    }
    let book_id = positional.first().copied().unwrap_or("");
    if action == "--weread-progress" && book_id.is_empty() {
        eprintln!("usage: kindle-reader --weread-progress BOOK_ID [--settings weread.lua] [--dry-run]");
        return 2;
    }
    if dry_run {
        let params: Vec<(&str, &str)> = if action == "--weread-progress" {
            vec![("bookId", book_id)]
        } else {
            Vec::new()
        };
        let api = if action == "--weread-shelf" { "/shelf/sync" } else { "/book/getprogress" };
        match weread::dry_run_summary(api, &params) {
            Ok(s) => {
                println!("{s}");
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        }
    } else {
        let creds = match weread::Credentials::from_settings_file(Path::new(&settings)) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        };
        let transport = weread::CurlTransport::default();
        match action {
            "--weread-progress" => match weread::fetch_progress(&transport, &creds, book_id) {
                Ok(p) => {
                    println!(
                        "weread_progress book_id={} percent={:.2} chapter_uid={} chapter_idx={} chapter_offset={} updated_at={} source={}",
                        p.book_id,
                        p.percent,
                        p.chapter_uid.as_deref().unwrap_or("-"),
                        p.chapter_idx,
                        p.chapter_offset,
                        p.updated_at,
                        p.source
                    );
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            },
            "--weread-shelf" => match weread::fetch_shelf(&transport, &creds) {
                Ok(s) => {
                    println!("weread_shelf total={}", s.total);
                    for b in &s.books {
                        println!(
                            "{}\t{}\t{}\t{}",
                            b.book_id,
                            b.title.replace(['\t', '\n', '\r'], " "),
                            b.author.replace(['\t', '\n', '\r'], " "),
                            b.progress.map(|p| format!("{p:.2}")).unwrap_or_else(|| "-".to_string())
                        );
                    }
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            },
            _ => {
                eprintln!("usage: kindle-reader --weread-progress BOOK_ID | --weread-shelf [--settings FILE] [--dry-run]");
                2
            }
        }
    }
}

