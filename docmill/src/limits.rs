//! Bound expansion before allocating dense tables and padded Markdown.
//! A ragged CSV or one very long column can otherwise expand quadratically.
use super::{Block, Document, Error, Limit, Result};

pub(crate) const CELL_LIMIT: usize = 1_000_000;
pub(crate) const TEXT_LIMIT: usize = 256 << 20;

pub(crate) fn check(limit: Limit, actual: usize, maximum: usize) -> Result<()> {
    if actual > maximum {
        return Err(Error::TooLarge {
            limit,
            maximum: maximum as u64,
            actual: actual as u64,
        });
    }
    Ok(())
}

impl Document {
    pub(crate) fn validate_tables(&self) -> Result<()> {
        let mut positions = 0usize;
        let mut padded = 0usize;
        for block in self.pages.iter().flat_map(|p| &p.blocks) {
            let (h, w) = match block {
                Block::Table(rows) => (rows.len(), rows.iter().map(Vec::len).max().unwrap_or(0)),
                Block::RichTable(rows, _) => {
                    (rows.len(), rows.iter().map(Vec::len).max().unwrap_or(0))
                }
                _ => continue,
            };
            positions = positions.saturating_add(h.saturating_mul(w));
            check(Limit::TableCells, positions, CELL_LIMIT)?;
            let mut widths = vec![0usize; w];
            match block {
                Block::Table(rows) => {
                    for row in rows {
                        for (width, cell) in widths.iter_mut().zip(row) {
                            *width = (*width).max(cell.len());
                        }
                    }
                }
                Block::RichTable(rows, _) => {
                    for row in rows {
                        for (j, cell) in row.iter().enumerate() {
                            let size = cell
                                .runs
                                .iter()
                                .map(|r| r.text.len() + r.link.as_ref().map_or(0, String::len))
                                .sum::<usize>();
                            for width in widths.iter_mut().skip(j).take(cell.width) {
                                *width = (*width).max(size);
                            }
                        }
                    }
                }
                _ => unreachable!(),
            }
            let row = widths
                .into_iter()
                .fold(1usize, |sum, n| sum.saturating_add(n.saturating_add(5)));
            padded = padded.saturating_add(row.saturating_mul(h.saturating_add(1)));
            check(Limit::ExpandedBytes, padded, TEXT_LIMIT)?;
        }
        Ok(())
    }
}
