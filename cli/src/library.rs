use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use docmill_library::{
    AddOptions, Converted, DocumentInfo, Kind, Library, Read, SearchOptions, Source,
};
use serde_json::json;
use std::{
    ffi::OsString,
    fs,
    io::{self, Write},
    path::Path,
};

const HELP: &str = "docmill lib FILE COMMAND [--json]

  add PATH [--name NAME] [--by-reference] [--max-bytes N] [--max-pages N]
  add MARKDOWN --index INDEX.json [--original PATH] [--name NAME]
  import OTHER_FILE
  list
  search QUERY [--doc ID] [--pages A-B] [--kind table|figure|text] [--limit N]
  read ID (--page P | --lines A-B | --table T | --figure F | --chunk C)
          [--max-bytes N]
  raw ID [-o PATH]
  rm ID

Add and import create a collection if absent and append to an existing one
without converting its documents again. Each document gets a new numeric ID.
With --index, add stores Markdown and the agent index written by 'docmill
convert --index' as they are. Add converts with --image-export-mode
placeholder --page-markers --compact-tables. Without --original, no original
is stored and raw fails. Import copies all documents of another collection.
Pages, lines and chunks start at one. Ranges include both ends. Table and
figure IDs use the agent index (e.g. '#/tables/0' or 0). Search defaults to
5 results. Read defaults to 4096 bytes. Raw writes original bytes to stdout,
or base64 in JSON. With -o it creates a new file. Removal is logical.
--json emits one JSON value on stdout or an error object on stderr.";

pub fn run(os: &[OsString]) -> Result<()> {
    let json = os.iter().any(|s| s == "--json");
    if !json {
        return dispatch(os, false);
    }

    // A decoder may catch its own unwind. Do not mix the default Rust
    // diagnostic with a JSON error. This hook belongs to this single-command
    // executable only. Library callers keep their own panic handling.
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let result = std::panic::catch_unwind(|| dispatch(os, true));
    std::panic::set_hook(hook);
    let message = match result {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(e)) => format!("{e:#}"),
        Err(_) => "unexpected library command failure".to_owned(),
    };
    eprintln!("{}", json!({"error":message}));
    std::process::exit(1);
}

fn dispatch(os: &[OsString], json: bool) -> Result<()> {
    let args = os
        .iter()
        .filter(|s| *s != "--json")
        .map(|s| s.to_str().context("expected UTF-8 library arguments"))
        .collect::<Result<Vec<_>>>()?;
    if args.iter().any(|s| matches!(*s, "--help" | "-h")) {
        if json {
            println!("{}", json!({"help":HELP}))
        } else {
            println!("{HELP}")
        }
        return Ok(());
    }
    let [file, cmd, rest @ ..] = args.as_slice() else {
        bail!(HELP)
    };
    let path = Path::new(file);
    match (*cmd, rest) {
        ("add", _) => return add(path, rest, json),
        ("import", [other]) => {
            let other = Library::open(other).with_context(|| format!("open {other}"))?;
            let docs = open_or_create(path)?.import(&other, &AddOptions::default())?;
            if json {
                println!("{}", serde_json::to_string(&docs)?)
            } else {
                docs.iter().for_each(added);
            }
            return Ok(());
        }
        _ => {}
    }
    let lib = Library::open(path).with_context(|| format!("open {file}"))?;
    match (*cmd, rest) {
        ("list", []) => {
            let docs = lib.list()?;
            if json {
                println!("{}", serde_json::to_string(&docs)?)
            } else {
                for d in &docs {
                    println!(
                        "{} pp  doc {}  {}  {} bytes  {} chunks{}",
                        d.pages,
                        d.id,
                        d.name,
                        d.size,
                        d.chunks,
                        if d.reference.is_some() {
                            "  [reference]"
                        } else if !d.has_original {
                            "  [no original]"
                        } else {
                            ""
                        }
                    );
                }
            }
        }
        ("rm", [id]) => {
            let id = id.parse()?;
            lib.remove(id)?;
            if json {
                println!("{}", json!({"removed":id}))
            } else {
                println!("Removed doc {id}")
            }
        }
        ("raw", [id, options @ ..]) => {
            let id = id.parse()?;
            match options {
                ["-o" | "--output", dest] => {
                    let dest = lib.materialize(id, dest)?;
                    if json {
                        println!("{}", json!({"doc_id":id,"path":dest}))
                    } else {
                        println!("{}", dest.display())
                    }
                }
                [] => {
                    let bytes = lib.raw(id)?;
                    if json {
                        println!("{}", json!({"doc_id":id,"base64":STANDARD.encode(bytes)}))
                    } else {
                        io::stdout().lock().write_all(&bytes)?
                    }
                }
                _ => bail!(HELP),
            }
        }
        ("read", [id, options @ ..]) => read(&lib, id.parse()?, options, json)?,
        ("search", args) => search(&lib, args, json)?,
        _ => bail!(HELP),
    }
    Ok(())
}

fn value<'a>(args: &mut impl Iterator<Item = &'a str>, flag: &str) -> Result<&'a str> {
    args.next()
        .with_context(|| format!("missing value for {flag}"))
}
fn range(s: &str) -> Result<(usize, usize)> {
    let (a, b) = s.split_once(['-', ':']).unwrap_or((s, s));
    let a = a.parse()?;
    let b = b.parse()?;
    ensure!(a > 0 && b >= a, "expected a one-based inclusive range");
    Ok((a, b))
}

fn add(path: &Path, rest: &[&str], json: bool) -> Result<()> {
    let [input, flags @ ..] = rest else {
        bail!(HELP)
    };
    let mut name = None;
    let mut index = None;
    let mut original = None;
    let mut options = AddOptions::default();
    let mut flags = flags.iter().copied();
    while let Some(flag) = flags.next() {
        match flag {
            "--name" => name = Some(value(&mut flags, flag)?),
            "--index" => index = Some(value(&mut flags, flag)?),
            "--original" => original = Some(value(&mut flags, flag)?),
            "--by-reference" => options.by_reference = true,
            "--max-bytes" => options.max_bytes = Some(value(&mut flags, flag)?.parse()?),
            "--max-pages" => options.max_pages = Some(value(&mut flags, flag)?.parse()?),
            _ => bail!("unknown add option {flag}"),
        }
    }
    let input = Path::new(input);
    ensure!(input.is_file(), "missing input file {}", input.display());
    ensure!(
        index.is_some() || original.is_none(),
        "--original needs --index"
    );
    let doc = if let Some(index) = index {
        ensure!(
            !options.by_reference && options.max_pages.is_none(),
            "--index takes no --by-reference or --max-pages"
        );
        let markdown = fs::read_to_string(input)
            .with_context(|| format!("read Markdown {}", input.display()))?;
        let index: docmill::AgentIndex = serde_json::from_slice(
            &fs::read(index).with_context(|| format!("read index {index}"))?,
        )
        .with_context(|| format!("parse index {index}"))?;
        let original = original
            .map(|p| fs::read(p).with_context(|| format!("read original {p}")))
            .transpose()?;
        let name = match name {
            Some(name) => name,
            None => Path::new(&index.source.file_name)
                .file_name()
                .and_then(|s| s.to_str())
                .context("index has no file name; use --name")?,
        };
        let converted = Converted {
            name,
            markdown: &markdown,
            index: &index,
            original: original.as_deref(),
        };
        open_or_create(path)?.add_converted(converted, &options)?
    } else if let Some(label) = name {
        open_or_create(path)?.add(Source::Path(input), label, &options)?
    } else {
        open_or_create(path)?.add_path(input, &options)?
    };
    if json {
        println!("{}", serde_json::to_string(&doc)?)
    } else {
        added(&doc);
    }
    Ok(())
}

fn added(doc: &DocumentInfo) {
    println!(
        "{} pp  doc {}  {}  {} chunks",
        doc.pages, doc.id, doc.name, doc.chunks
    );
}

fn open_or_create(path: &Path) -> Result<Library> {
    Ok(if path.try_exists()? {
        Library::open(path)?
    } else {
        Library::create(path)?
    })
}

fn read(lib: &Library, id: u32, args: &[&str], json: bool) -> Result<()> {
    let mut args = args.iter().copied();
    let mut selector = None;
    let mut cap = 4096;
    while let Some(flag) = args.next() {
        let val = value(&mut args, flag)?;
        let sel = match flag {
            "--page" => Read::Page(val.parse()?),
            "--lines" => {
                let (a, b) = range(val)?;
                Read::Lines(a, b)
            }
            "--table" => Read::Table(val),
            "--figure" => Read::Figure(val),
            "--chunk" => Read::Chunk(val.parse()?),
            "--max-bytes" => {
                cap = val.parse()?;
                continue;
            }
            _ => bail!("unknown read option {flag}"),
        };
        ensure!(selector.replace(sel).is_none(), "choose one read selector");
    }
    let passage = lib.read(
        id,
        selector.context("choose a page, lines, table, figure or chunk")?,
        cap,
    )?;
    if json {
        println!("{}", serde_json::to_string(&passage)?)
    } else {
        println!(
            "p{}  doc {}  L{}-{}{}\n{}",
            passage.page,
            id,
            passage.first_line,
            passage.last_line,
            if passage.truncated {
                "  [truncated]"
            } else {
                ""
            },
            passage.text
        );
    }
    Ok(())
}

fn search(lib: &Library, args: &[&str], json: bool) -> Result<()> {
    let mut opts = SearchOptions::default();
    let mut words = Vec::new();
    let mut args = args.iter().copied();
    while let Some(flag) = args.next() {
        match flag {
            "--doc" => opts.doc = Some(value(&mut args, flag)?.parse()?),
            "--pages" | "--page" => {
                let (start, end) = range(value(&mut args, flag)?)?;
                opts.pages = Some(start..=end)
            }
            "--kind" => {
                opts.kind = Some(match value(&mut args, flag)? {
                    "table" => Kind::Table,
                    "figure" => Kind::Figure,
                    "text" => Kind::Text,
                    _ => bail!("expected table, figure or text"),
                })
            }
            "--limit" => opts.limit = value(&mut args, flag)?.parse()?,
            _ if flag.starts_with("--") => bail!("unknown search option {flag}"),
            _ => words.push(flag),
        }
    }
    ensure!(!words.is_empty(), "missing search query");
    let hits = lib.search(&words.join(" "), &opts)?;
    if json {
        println!("{}", serde_json::to_string(&hits)?)
    } else {
        for h in hits {
            let heading = h.heading_path.join(" > ");
            let short = &heading[..heading.floor_char_boundary(120)];
            let item = h.item_id.as_deref().unwrap_or("text");
            println!(
                "p{}  doc {} ({})  L{}-{}  chunk {}  {}  {:.2}  {}\n  {}",
                h.page,
                h.doc_id,
                h.name,
                h.first_line,
                h.last_line,
                h.chunk_id,
                item,
                h.score,
                short,
                h.snippet
            );
        }
    }
    Ok(())
}
