//! pi-tui's fuzzy matcher: how the menu ranks commands, skills and paths.

/// pi-tui's `fuzzyFilter`: tokens split on whitespace and `/` must all match; best first.
pub fn fuzzy_filter<'a, T: Clone>(
    items: &'a [T],
    query: &str,
    text: impl Fn(&'a T) -> &'a str,
) -> Vec<T> {
    let tokens: Vec<&str> = query
        .split(|c: char| c.is_whitespace() || c == '/')
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return items.to_vec();
    }
    let mut scored: Vec<(f64, &T)> = items
        .iter()
        .filter_map(|item| Some((score_tokens(&tokens, text(item))?, item)))
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    scored.into_iter().map(|(_, item)| item.clone()).collect()
}

pub(super) fn score_tokens(tokens: &[&str], text: &str) -> Option<f64> {
    tokens.iter().map(|token| fuzzy_match(token, text)).sum()
}

/// pi-tui's `fuzzyMatch`: every character of `query` appears in `text` in order. Lower is
/// better: consecutive runs and word starts score well, gaps and late matches cost. A query
/// like `v2` also matches with its letters and digits swapped, and a longer one with its two
/// halves swapped (`resolvere` finds `review-resolve`), both after the in-order matches.
pub fn fuzzy_match(query: &str, text: &str) -> Option<f64> {
    let query: Vec<char> = query.to_lowercase().chars().collect();
    let text: Vec<char> = text.to_lowercase().chars().collect();
    if let Some(score) = match_chars(&query, &text) {
        return Some(score);
    }
    let is_digit = |c: &char| c.is_ascii_digit();
    let rotated =
        |at: usize| -> Vec<char> { query[at..].iter().chain(&query[..at]).copied().collect() };
    if let Some(at) = query
        .iter()
        .position(|c| is_digit(c) != is_digit(&query[0]))
    {
        let (head, tail) = query.split_at(at);
        let letters_digits = |a: &[char], b: &[char]| {
            a.iter().all(char::is_ascii_lowercase) && b.iter().all(is_digit)
        };
        if letters_digits(head, tail) || letters_digits(tail, head) {
            return match_chars(&rotated(at), &text).map(|score| score + 5.0);
        }
    }
    (MIN_HALF..=query.len().saturating_sub(MIN_HALF))
        .filter_map(|at| match_chars(&rotated(at), &text))
        .min_by(f64::total_cmp)
        .map(|score| score + 20.0)
}

/// The shortest half of a query that may be matched out of order.
const MIN_HALF: usize = 2;

fn match_chars(query: &[char], text: &[char]) -> Option<f64> {
    if query.is_empty() {
        return Some(0.0);
    }
    if query.len() > text.len() {
        return None;
    }
    let (mut matched, mut score, mut last, mut run) = (0, 0.0, -1isize, 0);
    for (i, &c) in text.iter().enumerate() {
        if matched == query.len() {
            break;
        }
        if c != query[matched] {
            continue;
        }
        let i = i as isize;
        if last == i - 1 {
            run += 1;
            score -= f64::from(run) * 5.0;
        } else {
            run = 0;
            if last >= 0 {
                score += (i - last - 1) as f64 * 2.0;
            }
        }
        if i == 0
            || matches!(
                text[i as usize - 1],
                ' ' | '\t' | '\n' | '-' | '_' | '.' | '/' | ':'
            )
        {
            score -= 10.0;
        }
        score += i as f64 * 0.1;
        last = i;
        matched += 1;
    }
    if matched < query.len() {
        return None;
    }
    if query == text {
        score -= 100.0;
    }
    Some(score)
}
