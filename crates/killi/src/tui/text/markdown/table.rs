use super::super::*;

use super::inline::inline;

fn cells(row: &str) -> Vec<String> {
    let row = row.trim();
    let row = row.strip_prefix('|').unwrap_or(row);
    let row = row.strip_suffix('|').unwrap_or(row);
    row.split('|').map(|cell| cell.trim().to_string()).collect()
}

fn is_separator(cells: &[String]) -> bool {
    cells.iter().all(|c| {
        let c = c.trim_matches(':');
        !c.is_empty() && c.chars().all(|ch| ch == '-')
    })
}

/// A table as aligned rows: a bold header over a rule, columns shrunk to fit `max_width`.
pub fn render_table(rows: &[String], max_width: usize) -> Vec<String> {
    let mut parsed: Vec<Vec<String>> = rows.iter().map(|r| cells(r)).collect();
    let header = parsed.len() > 1 && is_separator(&parsed[1]);
    let aligns: Vec<char> = if header {
        parsed[1]
            .iter()
            .map(|c| match (c.starts_with(':'), c.ends_with(':')) {
                (true, true) => 'c',
                (false, true) => 'r',
                _ => 'l',
            })
            .collect()
    } else {
        Vec::new()
    };
    if header {
        parsed.remove(1);
    }
    let count = parsed.iter().map(Vec::len).max().unwrap_or(0);
    let styled: Vec<Vec<String>> = parsed
        .iter()
        .map(|row| {
            (0..count)
                .map(|i| row.get(i).map_or(String::new(), |c| inline(c)))
                .collect()
        })
        .collect();
    let mut widths: Vec<usize> = (0..count)
        .map(|i| styled.iter().map(|row| width(&row[i])).max().unwrap_or(0))
        .collect();
    let overhead = 2 + 3 * count.saturating_sub(1);
    if max_width > 0 {
        while widths.iter().sum::<usize>() + overhead > max_width {
            let Some((widest, w)) = widths.iter().copied().enumerate().max_by_key(|&(_, w)| w)
            else {
                break;
            };
            if w <= 3 {
                break;
            }
            widths[widest] -= 1;
        }
    }
    let line = |row: &[String], bold: bool| {
        let cells: Vec<String> = row
            .iter()
            .enumerate()
            .map(|(i, cell)| {
                let cell = ellipsize(cell, widths[i]);
                let cell = if bold {
                    format!("{BOLD}{cell}{RESET}")
                } else {
                    cell
                };
                let pad = widths[i].saturating_sub(width(&cell));
                match aligns.get(i) {
                    Some('r') => format!("{}{cell}", " ".repeat(pad)),
                    Some('c') => {
                        format!("{}{cell}{}", " ".repeat(pad / 2), " ".repeat(pad - pad / 2))
                    }
                    _ => format!("{cell}{}", " ".repeat(pad)),
                }
            })
            .collect();
        format!("  {}", cells.join(&format!(" {FAINT}│{RESET} ")))
    };
    let mut out = Vec::new();
    for (n, row) in styled.iter().enumerate() {
        out.push(line(row, header && n == 0));
        if header && n == 0 {
            let rule: Vec<String> = widths.iter().map(|&w| "─".repeat(w)).collect();
            out.push(format!("  {FAINT}{}{RESET}", rule.join("─┼─")));
        }
    }
    out
}
