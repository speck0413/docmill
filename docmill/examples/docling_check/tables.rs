//! tables: not implemented yet.

use crate::RefPage;
use std::path::Path;

pub fn run(_pdf: &Path, _pages: &[RefPage]) -> anyhow::Result<()> {
    anyhow::bail!("stage tables is not implemented yet")
}
