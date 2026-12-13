use anyhow::{Context, Result, bail};
use docmill::{ImageMode, Output};
use std::{env, path::Path};
mod eval;
const HELP: &str = "usage: docmill convert <file> [--to md|json|text] [--image-export-mode placeholder|referenced|embedded] [-o <dir>] | docmill eval <REFERENCE> [-o EVAL.md]";
fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match &args[..] {
        [cmd, path, options @ ..] if cmd == "convert" => {
            let mut out = Path::new(".");
            let mut format = Output::Markdown;
            let mut mode = ImageMode::Embedded;
            for pair in options.chunks(2) {
                let arg = pair.get(1).context(HELP)?;
                match pair[0].to_str() {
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
            let d = docmill::convert(path)?;
            for w in &d.warnings {
                eprintln!("warning: {w}")
            }
            println!("{}", d.save(out, format, mode)?.display());
            Ok(())
        }
        [cmd, root] if cmd == "eval" => eval::run(Path::new(root), Path::new("EVAL.md")),
        [cmd, root, opt, out] if cmd == "eval" && opt == "-o" => {
            eval::run(Path::new(root), Path::new(out))
        }
        [cmd] if cmd == "--help" => {
            println!("{HELP}");
            Ok(())
        }
        _ => bail!(HELP),
    }
}
