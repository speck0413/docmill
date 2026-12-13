use anyhow::{Result, bail};
use std::{env, path::Path};
mod eval;
fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match &args[..] {
        [cmd, path, opt, out] if cmd == "convert" && opt == "-o" => {
            let d = docmill::convert(path)?;
            for w in &d.warnings {
                eprintln!("warning: {w}")
            }
            println!("{}", d.write(out)?.display());
            Ok(())
        }
        [cmd, root] if cmd == "eval" => eval::run(Path::new(root), Path::new("EVAL.md")),
        [cmd, root, opt, out] if cmd == "eval" && opt == "-o" => {
            eval::run(Path::new(root), Path::new(out))
        }
        _ => bail!("usage: docmill convert <file> -o <dir> | docmill eval <corpus> [-o EVAL.md]"),
    }
}
