use anyhow::{Context, Result, bail};
use docmill::{ImageMode, Output};
use std::{env, fs, path::Path};
mod eval;
mod library;
const HELP: &str = "docmill convert <file> [options]
docmill eval <REFERENCE> [-o EVAL.md]
docmill lib <file> add|import|list|search|read|raw|rm [--json]   See docmill lib --help
docmill --version

Conversion options
  -o, --output <dir>          Write to this directory (default .)
  --to md|json|text           Select output format (default md)
  --image-export-mode <mode>  Use embedded (default), referenced or placeholder
  --index                     Write <stem>.index.json beside Markdown
  --page-markers              Insert page comments in Markdown
  --compact-tables            Trim Markdown table padding
  --speaker-notes             Append presenter notes to each PPTX slide
  --strict-docling            Omit additional PDF figure labels
  --pdf-spacing native|docling
                              Join raised digits (default) or separate them
  --ocr auto|off|force        Recognize text in PDF pages without a usable text
                              layer and in large pictures (default auto), never,
                              or on every page instead of its text layer
  --from docling-json         Replay a saved DoclingDocument

Builds with the docling feature convert PDFs with Docling's PDF pipeline and its
models (folder $DOCMILL_DOCLING_MODELS, else docling-models beside docmill), and
also write <stem>.confidence.json, Docling's confidence report";
fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match &args[..] {
        [cmd, rest @ ..] if cmd == "lib" => library::run(rest),
        [cmd, flag]
            if (cmd == "convert" || cmd == "eval") && (flag == "--help" || flag == "-h") =>
        {
            println!("{HELP}");
            Ok(())
        }
        [cmd, path, options @ ..] if cmd == "convert" => {
            let mut out = Path::new(".");
            let mut format = Output::Markdown;
            let mut mode = ImageMode::Embedded;
            let mut replay = false;
            let mut indexed = false;
            let mut settings = docmill::Options::default();
            let mut md = docmill::MarkdownOptions::default();
            let mut args = options.iter();
            while let Some(flag) = args.next() {
                if flag == "--index" {
                    indexed = true;
                    continue;
                }
                if flag == "--speaker-notes" {
                    settings.speaker_notes = true;
                    continue;
                }
                if flag == "--strict-docling" {
                    settings.strict_docling = true;
                    continue;
                }
                if flag == "--compact-tables" {
                    md.compact_tables = true;
                    continue;
                }
                if flag == "--page-markers" {
                    md.page_markers = true;
                    continue;
                }
                let arg = args.next().context(HELP)?;
                match flag.to_str() {
                    Some("--from") if arg == "docling-json" => replay = true,
                    Some("--pdf-spacing") => {
                        settings.docling_spacing = match arg.to_str() {
                            Some("docling") => true,
                            Some("native") => false,
                            _ => bail!(HELP),
                        }
                    }
                    Some("--ocr") => {
                        settings.ocr = match arg.to_str().map(str::parse) {
                            Some(Ok(m)) => m,
                            _ => bail!(HELP),
                        }
                    }
                    Some("-o" | "--output") => out = Path::new(arg),
                    Some("--to") => {
                        format = match arg.to_str() {
                            Some("md") => Output::Markdown,
                            Some("json") => Output::Json,
                            Some("text") => Output::Text,
                            _ => bail!(HELP),
                        }
                    }
                    Some("--image-export-mode") => {
                        mode = match arg.to_str() {
                            Some("placeholder") => ImageMode::Placeholder,
                            Some("referenced") => ImageMode::Referenced,
                            Some("embedded") => ImageMode::Embedded,
                            _ => bail!(HELP),
                        }
                    }
                    _ => bail!(HELP),
                }
            }
            if indexed && format != Output::Markdown {
                bail!("--index requires Markdown output (--to md)")
            }
            let source = Path::new(path);
            let stem = source
                .file_stem()
                .and_then(|s| s.to_str())
                .context("missing filename")?;
            let target = out.join(format!(
                "{stem}.{}",
                match format {
                    Output::Markdown => "md",
                    Output::Json => "json",
                    Output::Text => "txt",
                }
            ));
            if target.exists() && target.canonicalize()? == source.canonicalize()? {
                bail!("output would overwrite the input, choose another -o directory")
            }
            // Builds with the docling feature convert PDFs with Docling's own pipeline.
            #[cfg(feature = "docling")]
            let docling = if !replay
                && source
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            {
                let dir = docmill::docling::pipeline::models_dir()?;
                // --pdf-spacing docling keeps Docling's "I 2 C"; the default joins it.
                let models =
                    docmill::docling::pipeline::Models::load(&dir, 4, !settings.docling_spacing)?;
                let c = docmill::docling::pipeline::convert_pdf(source, &models)?;
                fs::create_dir_all(out)?;
                fs::write(
                    out.join(format!("{stem}.confidence.json")),
                    serde_json::to_string(&c.confidence)?,
                )?;
                Some(c.document.to_json_string())
            } else {
                None
            };
            #[cfg(not(feature = "docling"))]
            let docling: Option<String> = None;
            if let Some(json) = &docling
                && format == Output::Json
                && mode == ImageMode::Embedded
            {
                // Docling's own key order, as export_to_dict writes it.
                fs::write(&target, json)?;
                println!("{}", target.display());
                return Ok(());
            }
            if replay || docling.is_some() {
                let (mut model, origin) = if let Some(json) = &docling {
                    let name = source
                        .file_name()
                        .and_then(|s| s.to_str())
                        .context("missing filename")?;
                    (
                        docmill::DoclingDocument(serde_json::from_str(json)?),
                        if indexed {
                            Some(docmill::IndexSource::new(name, &fs::read(source)?))
                        } else {
                            None
                        },
                    )
                } else if indexed {
                    let bytes = fs::read(source)?;
                    let name = source
                        .file_name()
                        .and_then(|s| s.to_str())
                        .context("missing filename")?;
                    (
                        docmill::DoclingDocument(serde_json::from_slice(&bytes)?),
                        Some(docmill::IndexSource::new(name, &bytes)),
                    )
                } else {
                    (
                        docmill::DoclingDocument(serde_json::from_reader(
                            std::io::BufReader::new(fs::File::open(source)?),
                        )?),
                        None,
                    )
                };
                anyhow::ensure!(
                    model.0["schema_name"] == "DoclingDocument" && model.0["body"].is_object(),
                    "expected DoclingDocument JSON"
                );
                if settings.strict_docling {
                    model.remove_figure_labels();
                }
                fs::create_dir_all(out)?;
                if mode == ImageMode::Referenced && format != Output::Text {
                    fs::create_dir_all(out.join(format!("{stem}_artifacts")))?;
                    for a in model.reference_images(
                        stem,
                        if out.is_absolute() {
                            out
                        } else {
                            Path::new("")
                        },
                    )? {
                        fs::write(out.join(a.path), a.png)?;
                    }
                }
                if mode == ImageMode::Placeholder
                    && format == Output::Json
                    && let Some(pics) = model.0["pictures"].as_array_mut()
                {
                    for pic in pics {
                        if let Some(v) = pic.as_object_mut() {
                            v.remove("image");
                        }
                    }
                }
                if let Some(source) = origin {
                    let (markdown, index) = model.export_indexed(mode, md, source);
                    fs::write(&target, markdown)?;
                    fs::write(out.join(format!("{stem}.index.json")), index.json())?;
                } else {
                    fs::write(
                        &target,
                        match format {
                            Output::Markdown => model.export_markdown(mode, md),
                            Output::Text => model.text(),
                            Output::Json => model.json(),
                        },
                    )?;
                }
                println!("{}", target.display());
                return Ok(());
            }
            settings.image_mode = mode;
            settings.page_markers = md.page_markers;
            settings.compact_tables = md.compact_tables;
            let d = docmill::convert_path(path, &settings)?;
            for w in &d.warnings {
                eprintln!("warning: {w}")
            }
            let file = if indexed {
                d.save_indexed(out)?.0
            } else {
                d.save_with_options(out, format, mode, md)?
            };
            println!("{}", file.display());
            Ok(())
        }
        [cmd, root] if cmd == "eval" => eval::run(Path::new(root), Path::new("EVAL.md")),
        [cmd, root, opt, out] if cmd == "eval" && opt == "-o" => {
            eval::run(Path::new(root), Path::new(out))
        }
        [cmd] if cmd == "--help" || cmd == "-h" => {
            println!("{HELP}");
            Ok(())
        }
        [cmd] if cmd == "--version" || cmd == "-V" => {
            println!("docmill {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => bail!(HELP),
    }
}
